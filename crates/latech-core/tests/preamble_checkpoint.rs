use latech_core::{InputSnapshot, JobClock, MemoryFiles, TexEngine, TexFormat, TexPreamble};

const LIMIT: usize = 4096;

fn format() -> TexFormat {
    let mut files = MemoryFiles::new();
    let mut init = TexEngine::initialization_with_provider(
        r"\catcode123=1 \catcode125=2 \catcode35=6
        \everyjob{\advance\count0 by1 \message{everyjob}}
        \def\begin#1{\message{begin #1}}\dump",
        "init.tex",
        &mut files,
    );
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    TexFormat::from_bytes(&init.capture_format().unwrap().to_bytes().unwrap()).unwrap()
}

fn source(prefix: &str, body: &str) -> InputSnapshot {
    InputSnapshot {
        path: "main.tex".into(),
        text: latech_core::SourceText::utf8(format!(
            "\\input input.tex\n{prefix}\n\\begin{{document}}% tail\r\n{body}\n\\end"
        )),
    }
}
fn files() -> MemoryFiles {
    let mut files = MemoryFiles::new();
    files
        .insert("input.tex", r"\def\word{saved}\message{Warning: \word}")
        .unwrap();
    files
}

fn run(mut job: TexEngine<'_>) -> String {
    let error = loop {
        match job.next() {
            Ok(Some(_)) => continue,
            Ok(None) => break None,
            Err(error) => break Some(error),
        }
    };
    let tokens = job.execution_token_count();
    let map = job.take_source_map();
    format!("{tokens} {error:?} {map:?}")
}
fn capture_point(
    format: &TexFormat,
    input: &InputSnapshot,
    clock: JobClock,
) -> (String, TexPreamble) {
    let mut provider = files();
    let mut saved = None;
    let mut job = format
        .start_job_with_source(input.clone(), &mut provider)
        .unwrap();
    job.set_job_clock(clock);
    job.set_execution_token_budget(LIMIT).unwrap();
    job.enable_source_typesetting().unwrap();
    let offset = input
        .text
        .as_bytes()
        .windows(6)
        .position(|w| w == br"\begin")
        .unwrap();
    job.watch_startup_date();
    job.capture_preamble_at(offset, |point| saved = point.capture());
    let result = run(job);
    (result, saved.unwrap())
}
fn capture(format: &TexFormat, input: &InputSnapshot, clock: JobClock) -> (String, Vec<u8>) {
    let (result, point) = capture_point(format, input, clock);
    (result, point.checkpoint_bytes(format).unwrap())
}
fn load(
    bytes: &[u8],
    format: &TexFormat,
    input: &InputSnapshot,
    clock: JobClock,
) -> Result<TexPreamble, String> {
    TexPreamble::restore_checkpoint(bytes, format, input, clock, LIMIT, |_| None)
}

#[test]
fn body_changes_preserve_everyjob_hooks_origins_budgets_and_sibling_isolation() {
    let format = format();
    let clock = JobClock::new(2026, 1, 1, 15).unwrap();
    let before = r"\setrandomseed 23 \message{\uniformdeviate100}\def\inprefix{\word}";
    let initial = source(before, r"\message{first \inprefix}");
    let (fresh, bytes) = capture(&format, &initial, clock);
    let point = load(&bytes, &format, &initial, clock).unwrap();
    assert_eq!(run(point.resume(&mut files())), fresh);
    for body in [
        r"\message{\the\count0/\inprefix/\the\time/\uniformdeviate100}",
        r"\message{\word}\undefined",
        r"\def\word{other}\message{\inprefix}",
        &r"\relax ".repeat(LIMIT),
    ] {
        let changed = source(before, body);
        let now = JobClock::new(2027, 2, 2, 17).unwrap();
        let expected = capture(&format, &changed, now).0;
        let restored = load(&bytes, &format, &changed, now).unwrap();
        assert_eq!(run(restored.resume(&mut files())), expected);
    }
    assert_eq!(run(point.resume(&mut files())), fresh);
    assert!(
        TexPreamble::restore_checkpoint(&bytes, &format, &initial, clock, LIMIT + 1, |_| None)
            .is_err()
    );
    let mut changed = initial.clone();
    changed.text = latech_core::SourceText::utf8(
        String::from_utf8(initial.text.as_bytes().to_vec())
            .unwrap()
            .replace("tail", "TAIL"),
    );
    assert!(load(&bytes, &format, &changed, clock).is_err());
}

#[test]
fn checkpoint_roundtrip_and_validation_order() {
    let format = format();
    let clock = JobClock::new(2026, 1, 1, 15).unwrap();
    let input = source(r"\def\saved#1{\word#1}", r"\message{\saved{!}}");
    let (_, mut bytes) = capture(&format, &input, clock);
    let point = load(&bytes, &format, &input, clock).unwrap();
    assert_eq!(point.checkpoint_bytes(&format).unwrap(), bytes);
    let error = |data: &[u8]| load(data, &format, &input, clock).err().unwrap();
    assert_eq!(
        error(&bytes[..47]),
        "native format at byte 16: truncated data"
    );
    *bytes.last_mut().unwrap() ^= 1;
    assert!(error(&bytes).ends_with("corrupt checkpoint"));
    let identity = format.checkpoint_identity().unwrap();
    let offset = bytes
        .windows(identity.len())
        .position(|window| window == identity.as_bytes())
        .unwrap();
    bytes[offset] ^= 1;
    assert!(error(&bytes).ends_with("changed format identity"));
    bytes[16] ^= 1;
    assert_eq!(
        error(&bytes),
        "native format at byte 48: invalid checkpoint header"
    );
}

#[test]
fn observed_clock_and_corrupted_or_foreign_states_are_rejected() {
    let format = format();
    let clock = JobClock::new(2026, 1, 1, 15).unwrap();
    let later = JobClock::new(2027, 2, 2, 17).unwrap();
    for read in [
        r"\the\year",
        r"\the\month",
        r"\the\day",
        r"\the\time",
        r"\pdfcreationdate",
    ] {
        let input = source(&format!("\\message{{{read}}}"), "");
        let (expected, mut bytes) = capture(&format, &input, clock);
        assert_eq!(
            run(load(&bytes, &format, &input, clock)
                .unwrap()
                .resume(&mut files())),
            expected
        );
        assert!(load(&bytes, &format, &input, later).is_err());
        assert!(TexFormat::from_bytes(&bytes).is_err());
        for len in [0, 7, 60, 75, bytes.len() - 1] {
            assert!(load(&bytes[..len], &format, &input, clock).is_err());
        }
        for index in [0, 8, 12, 16, 48, 60, bytes.len() - 1] {
            bytes[index] ^= 1;
            assert!(load(&bytes, &format, &input, clock).is_err());
            bytes[index] ^= 1;
        }
    }
}

#[test]
fn timestamp_observations_include_seconds_and_offset_and_assignments_survive() {
    let format = format();
    let clock = JobClock::new(2026, 1, 1, 15).unwrap();
    let now = clock.with_seconds_and_offset(2, 30).unwrap();
    let dated = source(r"\message{\pdfcreationdate}", "");
    let (_, bytes) = capture(&format, &dated, now);
    for changed in [
        clock.with_seconds_and_offset(3, 30).unwrap(),
        clock.with_seconds_and_offset(2, -30).unwrap(),
    ] {
        assert!(load(&bytes, &format, &dated, changed).is_err());
    }
    let assigned = source(
        r"\year=1999 \advance\time by 1 ",
        r"\message{\the\year/\the\time/\pdfcreationdate}",
    );
    let (_, bytes) = capture(&format, &assigned, now);
    let refreshed = clock.with_seconds_and_offset(59, 0).unwrap();
    let expected = capture(&format, &assigned, refreshed).0;
    assert_eq!(
        run(load(&bytes, &format, &assigned, refreshed)
            .unwrap()
            .resume(&mut files())),
        expected
    );
}

fn dated_format(hook: &str) -> TexFormat {
    let source = format!(
        r"\catcode123=1 \catcode125=2 \catcode35=6 \catcode95=11
        \everyjob{{\edef\c_sys_timestamp_str{{\pdfcreationdate}}{hook}}}
        \def\begin#1{{\message{{begin #1}}}}\dump"
    );
    let mut files = MemoryFiles::new();
    let mut init = TexEngine::initialization_with_provider(&source, "init.tex", &mut files);
    init.enable_format_capture().unwrap();
    init.run_format_initialization().unwrap();
    TexFormat::from_bytes(&init.capture_format().unwrap().to_bytes().unwrap()).unwrap()
}

#[test]
fn startup_date_observation_includes_aliases_comparisons_and_redefinitions() {
    let format = dated_format("");
    for (input, untouched) in [
        (r"\message{\the\time}", true),
        (r"\message{\creationdate}", false),
        (r"\message{\meaning\c_sys_timestamp_str}", false),
        (r"\let\alias\c_sys_timestamp_str", false),
        (r"\ifx\c_sys_timestamp_str\relax\fi", false),
        (r"\def\c_sys_timestamp_str{new}", false),
        (r"\message{\csname c_sys_timestamp_str\endcsname}", false),
    ] {
        let mut job = format.start_job(input, "main.tex").unwrap();
        job.watch_startup_date();
        while job.next().unwrap().is_some() {}
        assert!(job.read_creation_date());
        assert_eq!(
            job.unobserved_startup_date().is_some(),
            untouched,
            "{input}"
        );
    }
}

#[test]
fn refreshed_startup_date_matches_fresh_body_origins_writes_and_errors() {
    let format = dated_format("");
    let old = JobClock::from_unix_seconds(1_800_000_001).unwrap();
    let now = JobClock::from_unix_seconds(1_800_000_118).unwrap();
    let before = r"\setrandomseed 42 \message{\uniformdeviate10}";
    let (_, mut bytes) = capture(&format, &source(before, ""), old);
    for body in [
        r"\message{\c_sys_timestamp_str/\pdfcreationdate/\the\time/\uniformdeviate10}",
        r"\edef\x{\c_sys_timestamp_str}\message{\x}\undefined",
        r"\immediate\openout1=main.aux \immediate\write1{\c_sys_timestamp_str}\immediate\closeout1",
    ] {
        let changed = source(before, body);
        let fresh = capture(&format, &changed, now).0;
        let restored = load(&bytes, &format, &changed, now).unwrap();
        assert_eq!(run(restored.resume(&mut files())), fresh);
    }
    let input = source(before, "");
    assert!(
        load(
            &bytes,
            &format,
            &input,
            now.with_seconds_and_offset(58, 60).unwrap()
        )
        .is_err()
    );
    let index = bytes
        .windows(17)
        .position(|w| w.starts_with(b"D:2027"))
        .unwrap();
    bytes[index + 14] ^= 1;
    assert!(load(&bytes, &format, &input, now).is_err());
}

#[test]
fn startup_replay_rejects_other_date_effects_and_later_consumers() {
    let old = JobClock::from_unix_seconds(1_800_000_001).unwrap();
    let now = JobClock::from_unix_seconds(1_800_000_058).unwrap();
    for hook in [
        r"\message{\c_sys_timestamp_str}",
        r"\let\other\c_sys_timestamp_str",
        r"\edef\other{\c_sys_timestamp_str}",
        r"\edef\match{\detokenize{D:20270115080001Z}}\ifx\match\c_sys_timestamp_str\count4=2 \fi",
        r"\input input.tex ",
    ] {
        let format = dated_format(hook);
        let input = source(r"\message{ready}", "");
        let (_, bytes) = capture(&format, &input, old);
        assert!(load(&bytes, &format, &input, now).is_err(), "{hook}");
    }
    let format = dated_format("");
    for prefix in [
        r"\message{\pdfcreationdate}",
        r"\let\other\c_sys_timestamp_str",
        r"\edef\other{\c_sys_timestamp_str}",
        r"\ifx\c_sys_timestamp_str\relax\count4=1 \fi",
        r"\def\c_sys_timestamp_str{new}",
    ] {
        let input = source(&format!(r"{prefix}\message{{ready}}"), "");
        let (expected, bytes) = capture(&format, &input, old);
        assert_eq!(
            run(load(&bytes, &format, &input, old)
                .unwrap()
                .resume(&mut files())),
            expected
        );
        assert!(load(&bytes, &format, &input, now).is_err(), "{prefix}");
    }
}

const TIME_CONSTANTS: &str = r"\mathchardef\c_sys_minute_int=\time \mathchardef\c_sys_hour_int=0 ";

#[test]
fn isolated_startup_time_refreshes_both_constants_and_watches_resumed_uses() {
    let old = JobClock::from_unix_seconds(1_797_552_059).unwrap();
    let now = JobClock::from_unix_seconds(1_797_552_060).unwrap();
    let format = dated_format(TIME_CONSTANTS);
    let prefix = r"\edef\today{\the\year/\the\month/\the\day}";
    let (_, bytes) = capture(&format, &source(prefix, ""), old);
    let edited = source(
        prefix,
        r"\message{\today/\the\time/\number\c_sys_minute_int/\number\c_sys_hour_int/\c_sys_timestamp_str}",
    );
    let state = load(&bytes, &format, &edited, now).unwrap();
    let mut provider = files();
    let mut job = state.resume(&mut provider);
    assert_eq!(
        job.observed_clock_registers(),
        [Some(2026), Some(12), Some(18), None]
    );
    while job.next().unwrap().is_some() {}
    assert_eq!(job.observed_clock_registers()[3], Some(1));
    drop(job);
    assert_eq!(
        run(state.resume(&mut files())),
        capture(&format, &edited, now).0
    );
    for body in [
        r"\let\alias\c_sys_minute_int",
        r"\ifx\c_sys_hour_int\relax\fi",
    ] {
        let input = source(prefix, body);
        let point = load(&bytes, &format, &input, now).unwrap();
        let mut job = point.resume(&mut provider);
        while job.next().unwrap().is_some() {}
        assert_eq!(job.observed_clock_registers()[3], Some(1), "{body}");
        assert!(job.unobserved_startup_date().is_some());
    }
}

#[test]
fn a_saved_file_size_depends_on_the_length_of_the_unread_body() {
    let clock = JobClock::new(2026, 12, 25, 30).unwrap();
    let format = format();
    for (prefix, can_shorten) in [
        (r"\message{ready}", true),
        (r"\message{\pdffilesize{main.tex}}", false),
    ] {
        let (_, point) = capture_point(&format, &source(prefix, "old"), clock);
        assert!(point.accepts(&source(prefix, "new")));
        assert_eq!(point.accepts(&source(prefix, "x")), can_shorten);
    }
}

#[test]
fn live_points_refresh_only_unobserved_startup_values_and_keep_siblings_unchanged() {
    let old = JobClock::from_unix_seconds(1_797_552_059).unwrap();
    let later = JobClock::from_unix_seconds(1_797_552_149).unwrap();
    let tick = JobClock::from_unix_seconds(1_797_552_058).unwrap();
    let body = r"\message{\the\time/\number\c_sys_minute_int/\number\c_sys_hour_int/\c_sys_timestamp_str/\pdfcreationdate}";
    for (hook, prefix, seconds, minutes) in [
        ("", "", true, true),
        ("", r"\edef\now{\the\time}", true, false),
        ("", r"\time=0 ", true, false),
        ("", r"\let\alias\c_sys_minute_int", true, false),
        ("", r"\edef\now{\c_sys_timestamp_str}", false, false),
        ("", r"\edef\now{\pdfcreationdate}", false, false),
        (r"\edef\other{\the\time}", "", true, false),
        (r"\let\alias\c_sys_timestamp_str", "", false, false),
    ] {
        let format = dated_format(&format!("{TIME_CONSTANTS}{hook}"));
        let input = source(&format!(r"{prefix}\message{{ready}}"), body);
        let (original, point) = capture_point(&format, &input, old);
        assert_eq!(
            original.split_whitespace().nth(1),
            Some("None"),
            "{hook}{prefix} {original}"
        );
        for (now, allowed) in [(tick, seconds), (later, minutes)] {
            let next = point.with_job_clock(&format, &input, old, now);
            assert_eq!(next.is_some(), allowed, "{hook}{prefix} at {now:?}");
            if let Some(next) = next {
                assert_eq!(
                    run(next.resume(&mut files())),
                    capture_point(&format, &input, now).0
                );
            }
        }
        assert_eq!(run(point.resume(&mut files())), original);
    }
}

#[test]
fn changed_minutes_reject_derived_state_and_keep_same_minute_hits() {
    let old = JobClock::from_unix_seconds(1_797_552_003).unwrap();
    let later = JobClock::from_unix_seconds(1_797_552_059).unwrap();
    let now = JobClock::from_unix_seconds(1_797_552_060).unwrap();
    let format = dated_format(TIME_CONSTANTS);
    for prefix in [
        r"\edef\copy{\the\time}",
        r"\let\alias\time \ifnum\alias=0 \count4=2 \fi",
        r"\message{\number\c_sys_minute_int}",
        r"\let\copy\c_sys_hour_int",
        r"\mathchardef\c_sys_minute_int=0 ",
        r"\time=0 ",
    ] {
        let input = source(&format!(r"{prefix}\message{{ready}}"), "");
        let (_, bytes) = capture(&format, &input, old);
        assert!(load(&bytes, &format, &input, now).is_err(), "{prefix}");
        assert!(load(&bytes, &format, &input, later).is_ok(), "{prefix}");
    }
    for hook in [
        r"\edef\copy{\the\time}",
        r"\message{\number\c_sys_minute_int}",
        r"\count3=\time ",
        r"\ifnum\time=0 \relax\fi",
    ] {
        let format = dated_format(&format!("{TIME_CONSTANTS}{hook}"));
        let input = source(r"\message{ready}", "");
        let (_, bytes) = capture(&format, &input, old);
        assert!(load(&bytes, &format, &input, now).is_err(), "{hook}");
    }
}

const RANDOM_SEED: &str = r"\begingroup
\c@pgfmath@counta=\time%
\multiply\c@pgfmath@counta by\year%
\ifnum\c@pgfmath@counta=0
  \c@pgfmath@counta=1
\fi
\xdef\pgfmath@rnd@z{\the\c@pgfmath@counta}% The seed.
\endgroup
\def\generate{\count5=\pgfmath@rnd@z}
";

fn seeded(prefix: &str, body: &str, seed: &str) -> (InputSnapshot, MemoryFiles) {
    let mut files = MemoryFiles::new();
    files.insert("random.tex", seed).unwrap();
    let text = format!(
        "\\catcode64=11 \\countdef\\c@pgfmath@counta=20 {prefix}\\input random.tex\n\\message{{ready}}\n\\begin{{document}}\n{body}\n\\end"
    );
    let input = InputSnapshot {
        path: "main.tex".into(),
        text: latech_core::SourceText::utf8(text),
    };
    (input, files)
}

fn capture_seeded(
    format: &TexFormat,
    (input, mut files): (InputSnapshot, MemoryFiles),
    clock: JobClock,
) -> (String, Vec<u8>) {
    let mut saved = None;
    let mut job = format
        .start_job_with_source(input.clone(), &mut files)
        .unwrap();
    job.set_job_clock(clock);
    job.set_execution_token_budget(LIMIT).unwrap();
    job.enable_source_typesetting().unwrap();
    job.watch_startup_date();
    let offset = input
        .text
        .as_bytes()
        .windows(6)
        .position(|w| w == br"\begin");
    job.capture_preamble_at(offset.unwrap(), |point| saved = point.capture());
    (run(job), saved.unwrap().checkpoint_bytes(format).unwrap())
}

#[test]
fn an_untouched_pgf_seed_follows_the_job_clock() {
    // 00:20 to 00:21, five digits in both products.
    let old = JobClock::from_unix_seconds(1_797_553_259).unwrap();
    let now = JobClock::from_unix_seconds(1_797_553_260).unwrap();
    let format = dated_format(TIME_CONSTANTS);
    let (_, bytes) = capture_seeded(&format, seeded("", "", RANDOM_SEED), old);
    let point = |body, clock| {
        let (input, files) = seeded("", body, RANDOM_SEED);
        (load(&bytes, &format, &input, clock), files)
    };
    for body in [
        r"\message{no use}",
        r"\generate\message{\the\count5/\the\time}",
        r"\edef\copy{\pgfmath@rnd@z}\message{\copy}\undefined",
    ] {
        let (state, mut files) = point(body, now);
        assert_eq!(
            run(state.unwrap().resume(&mut files)),
            capture_seeded(&format, seeded("", body, RANDOM_SEED), now).0,
            "{body}"
        );
    }
    for (body, used) in [
        (r"\relax", false),
        // Reading over the name in a definition or a skipped branch reveals nothing.
        (
            r"\def\other{\pgfmath@rnd@z}\iffalse\pgfmath@rnd@z\fi",
            false,
        ),
        (r"\generate", true),
        (r"\let\other\pgfmath@rnd@z", true),
        (r"\def\pgfmath@rnd@z{7}", true),
    ] {
        let (state, mut files) = point(body, now);
        let state = state.unwrap();
        let mut job = state.resume(&mut files);
        while job.next().unwrap().is_some() {}
        assert_eq!(job.observed_clock_registers()[3].is_some(), used, "{body}");
        assert_eq!(job.observed_clock_registers()[0], Some(2026), "{body}");
    }
    // 00:04 has four digits. Another year changes a register the file read.
    for clock in [
        JobClock::from_unix_seconds(1_797_552_240).unwrap(),
        JobClock::from_unix_seconds(1_797_553_260 + 366 * 86400).unwrap(),
    ] {
        assert!(point("", clock).0.is_err());
    }
}

#[test]
fn a_used_or_unfamiliar_pgf_seed_keeps_its_minute() {
    let old = JobClock::from_unix_seconds(1_797_553_203).unwrap();
    let later = JobClock::from_unix_seconds(1_797_553_259).unwrap();
    let now = JobClock::from_unix_seconds(1_797_553_260).unwrap();
    let format = dated_format(TIME_CONSTANTS);
    let after = |tail: &str| format!("{RANDOM_SEED}{tail}");
    for (prefix, seed) in [
        ("", after(r"\generate")),
        ("", after(r"\let\copy\pgfmath@rnd@z")),
        ("", after(r"\def\pgfmath@rnd@z{9}")),
        ("", after(r"\count7=\time")),
        ("", after(RANDOM_SEED)),
        ("", RANDOM_SEED.replace("=1\n", "=2\n")),
        (r"\let\fi@\fi\let\multiply\advance", RANDOM_SEED.to_owned()),
        (r"\year=2020 ", RANDOM_SEED.to_owned()),
        (r"\def\pgfmath@rnd@z{1}", RANDOM_SEED.to_owned()),
        (r"\tracingassigns=1 ", RANDOM_SEED.to_owned()),
    ] {
        let (_, bytes) = capture_seeded(&format, seeded(prefix, "", &seed), old);
        let (input, _) = seeded(prefix, "", &seed);
        assert!(
            load(&bytes, &format, &input, now).is_err(),
            "{prefix} {seed}"
        );
        assert!(
            load(&bytes, &format, &input, later).is_ok(),
            "{prefix} {seed}"
        );
    }
}
