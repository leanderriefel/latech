use latech_core::{TexEngine, TexInputMode};
use latech_pdf::execute_source;

fn engine(source: &str) -> TexEngine<'_> {
    let mut engine = TexEngine::new_initialization(source);
    engine.set_input_mode(TexInputMode::ClassicBytes).unwrap();
    engine.enable_pdftex_compatibility().unwrap();
    engine.enable_source_typesetting().unwrap();
    engine
}

fn render_text(source: &str) -> String {
    let mut engine = engine(source);
    let mut job = execute_source(&mut engine).expect("source execution");
    let pdf = job
        .pages
        .render(&[], Default::default())
        .expect("source PDF rendering");
    String::from_utf8_lossy(&pdf).into_owned()
}

fn execution_error(source: &str) -> String {
    let mut engine = engine(source);
    loop {
        match engine.next() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("expected source error"),
            Err(error) => return error.message,
        }
    }
}

fn page(prefix: &str) -> String {
    format!(
        r"\catcode123=1 \catcode125=2 \pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
{prefix}
\shipout\hbox{{\vrule width 1pt height 1pt}}\end"
    )
}

#[test]
fn pdfmapfile_accepts_default_and_other_maps_fail_explicitly() {
    let pdf = render_text(&page(r"\pdfmapfile{pdftex.map}"));
    assert!(pdf.starts_with("%PDF-1.7"));
    let error = execution_error(&page(r"\pdfmapfile{other.map}"));
    assert!(
        error.contains(r"\pdfmapfile{other.map} is unsupported"),
        "{error}"
    );
}

#[test]
fn suppress_ptex_info_masks_only_generated_fields() {
    let default = render_text(&page(r"\pdfinfo{/Subject (sample)}"));
    assert!(default.contains("/Creator <546558>"), "{default}");
    assert!(default.contains("/Producer <4C61746563682D"), "{default}");
    assert!(
        default.contains("/PTEX.Fullbanner <54686973206973204C617465636820"),
        "{default}"
    );

    let only_file_name = render_text(&page(r"\pdfinfo{/Subject (sample)} \pdfsuppressptexinfo=2"));
    assert!(
        only_file_name.contains("/PTEX.Fullbanner <54686973206973204C617465636820"),
        "{only_file_name}"
    );

    let suppressed = render_text(&page(r"\pdfinfo{/Subject (sample)} \pdfsuppressptexinfo=1"));
    assert!(suppressed.contains("/Creator <546558>"), "{suppressed}");
    assert!(
        suppressed.contains("/Producer <4C61746563682D"),
        "{suppressed}"
    );
    assert!(!suppressed.contains("/PTEX.Fullbanner"), "{suppressed}");

    let explicit = render_text(&page(
        r"\pdfsuppressptexinfo=3 \pdfinfo{/PTEX.Fullbanner (explicit) /Producer (custom)}",
    ));
    assert!(
        explicit.contains("/PTEX.Fullbanner <6578706C69636974>"),
        "{explicit}"
    );
    assert!(explicit.contains("/Producer <637573746F6D>"), "{explicit}");
    assert!(
        !explicit.contains("54686973206973204C617465636820"),
        "{explicit}"
    );

    let all_bits = render_text(&page(
        r"\pdfsuppressptexinfo=15 \pdfinfo{/Subject (sample)}",
    ));
    assert!(all_bits.contains("/Creator <546558>"), "{all_bits}");
    assert!(all_bits.contains("/Producer <4C61746563682D"), "{all_bits}");
    assert!(!all_bits.contains("/PTEX.Fullbanner"), "{all_bits}");

    let pdf_two = render_text(&page(
        r"\pdfmajorversion=2 \pdfminorversion=0 \pdfsuppressptexinfo=1 \pdfinfo{/Subject (sample)}",
    ));
    assert!(pdf_two.contains("%PDF-2.0"));
    assert!(pdf_two.contains("/Creator <546558>"), "{pdf_two}");
    assert!(!pdf_two.contains("PTEX_Fullbanner"), "{pdf_two}");
    assert!(!pdf_two.contains("PTEX.Fullbanner"), "{pdf_two}");
}

#[test]
fn pdftrailerid_seeds_or_suppresses_the_trailer_identifier() {
    let seeded = render_text(&page(r"\pdftrailerid{2350CAD05F8A7AF0AA4058486855344F}"));
    assert!(
        seeded.contains(
            " /ID [<9BD18DF3359C1216B83ADB4AA401CC9A><9BD18DF3359C1216B83ADB4AA401CC9A>]"
        ),
        "{seeded}"
    );

    let appended = render_text(&page(
        r"\pdftrailerid{2350CAD05F8A7AF0AA4058486855344F}\pdftrailerid{seed}",
    ));
    assert!(
        appended.contains(
            " /ID [<6F22CBCC02C7F191FD0B923F2DE4BFEE><6F22CBCC02C7F191FD0B923F2DE4BFEE>]"
        ),
        "{appended}"
    );
    assert!(!appended.contains("9BD18DF3359C1216B83ADB4AA401CC9A"));

    let default_pdf_two = render_text(&page(r"\pdfmajorversion=2 \pdfminorversion=0"));
    assert!(default_pdf_two.contains(" /ID [<"), "{default_pdf_two}");
    let suppressed = render_text(&page(
        r"\pdfmajorversion=2 \pdfminorversion=0 \pdftrailerid{}",
    ));
    assert!(!suppressed.contains(" /ID ["), "{suppressed}");
}
