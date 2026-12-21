use std::collections::{BTreeSet, HashMap, HashSet};

use super::{
    expression::{Regex, split_fixed_list},
    xml::Node,
};

#[derive(Debug, Clone)]
pub(super) struct FieldSpec {
    pub name: String,
    pub fieldtype: String,
    pub datatype: String,
    pub skip_output: bool,
}

#[derive(Debug, Clone, Default)]
pub(super) struct MapStep {
    pub type_source: Option<String>,
    pub type_target: Option<String>,
    pub field_source: Option<String>,
    pub field_target: Option<String>,
    pub field_set: Option<String>,
    pub field_value: Option<String>,
    pub notfield: Option<String>,
    pub null: bool,
    pub origfieldval: bool,
    pub origfield: bool,
    pub origentrytype: bool,
    pub append: bool,
    pub appendstrict: bool,
    pub entry_null: bool,
    pub entrykey_cited: bool,
    pub entrykey_nocited: bool,
    pub entrykey_citedornocited: bool,
    pub entrykey_allnocited: bool,
    pub entrykey_starnocited: bool,
    pub final_step: bool,
    pub overwrite: Option<bool>,
    pub regex_match: Option<RegexMatch>,
    pub fixed_matches: Option<FixedMatches>,
    pub replace: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) struct RegexMatch {
    pub regex: Regex,
    pub pattern: String,
    pub case_insensitive: bool,
    pub negated: bool,
}

#[derive(Debug, Clone)]
pub(super) struct FixedMatches {
    pub values: Vec<String>,
    pub case_insensitive: bool,
}

#[derive(Debug, Clone)]
pub(super) struct SourceMap {
    pub steps: Vec<MapStep>,
    pub unsupported: bool,
    pub overwrite: bool,
    pub foreach: Option<String>,
    pub refsection: Option<usize>,
    pub per_type: Vec<String>,
    pub per_nottype: Vec<String>,
    pub per_datasource: Vec<String>,
}

#[derive(Debug, Clone)]
pub(super) struct DataSource {
    pub section: usize,
    pub path: String,
    pub datatype: String,
    pub kind: String,
    pub glob: bool,
    pub span: (usize, usize),
}

#[derive(Debug, Clone)]
pub(super) struct Citekey {
    pub section: usize,
    pub key: String,
    pub order: u32,
    pub intorder: u32,
    pub nocite: bool,
    pub span: (usize, usize),
}

#[derive(Debug, Clone)]
pub(super) struct SortItem {
    pub field: String,
    pub literal: bool,
}

#[derive(Debug, Clone)]
pub(super) struct SortPass {
    pub items: Vec<SortItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DataListFilter {
    pub kind: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FilterGroup {
    pub filters: Vec<DataListFilter>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DataList {
    pub section: usize,
    pub name: String,
    pub list_type: String,
    pub sorting_template: String,
    pub sorting_name_key_template: String,
    pub label_prefix: String,
    pub unique_name_template: String,
    pub label_alpha_name_template: String,
    pub name_hash_template: String,
    pub filters: Vec<FilterGroup>,
}

impl DataList {
    pub(super) fn same_identity(&self, other: &Self) -> bool {
        self.section == other.section
            && self.name == other.name
            && self.list_type == other.list_type
            && self.sorting_template == other.sorting_template
            && self.sorting_name_key_template == other.sorting_name_key_template
            && self.label_prefix == other.label_prefix
            && self.unique_name_template == other.unique_name_template
            && self.label_alpha_name_template == other.label_alpha_name_template
            && self.name_hash_template == other.name_hash_template
    }

    /// Matches the global entry list Biber creates for a section when the BCF
    /// does not already declare it.
    pub(super) fn is_global_default(&self, sorting_template: &str) -> bool {
        self.list_type == "entry"
            && self.sorting_template == sorting_template
            && self.sorting_name_key_template == "global"
            && self.label_prefix.is_empty()
            && self.unique_name_template == "global"
            && self.label_alpha_name_template == "global"
            && self.name_hash_template == "global"
            && self.name == format!("{sorting_template}/global//global/global/global")
    }

    pub(super) fn global_default(section: usize, sorting_template: &str) -> Self {
        Self {
            section,
            name: format!("{sorting_template}/global//global/global/global"),
            list_type: "entry".to_owned(),
            sorting_template: sorting_template.to_owned(),
            sorting_name_key_template: "global".to_owned(),
            label_prefix: String::new(),
            unique_name_template: "global".to_owned(),
            label_alpha_name_template: "global".to_owned(),
            name_hash_template: "global".to_owned(),
            filters: Vec::new(),
        }
    }
}

#[derive(Debug)]
pub(super) struct BcfControl {
    pub version: String,
    pub bbl_version: String,
    pub presort: String,
    pub fields: HashMap<String, FieldSpec>,
    pub datafield_sets: HashMap<String, Vec<String>>,
    pub entry_types: HashSet<String>,
    pub maps: Vec<SourceMap>,
    pub datasources: Vec<DataSource>,
    pub citekeys: Vec<Citekey>,
    pub sorting_templates: HashMap<String, Vec<SortPass>>,
    pub datalists: Vec<DataList>,
    pub section_numbers: BTreeSet<usize>,
    pub global_sorting_template: Option<String>,
}

#[derive(Debug)]
pub(super) struct Issue {
    pub span: (usize, usize),
    pub message: String,
    pub warning: bool,
}

#[derive(Debug)]
pub(super) struct Parsed {
    pub control: BcfControl,
    pub issues: Vec<Issue>,
}

pub(super) fn parse(root: &Node) -> Parsed {
    let mut issues = Vec::new();
    let mut has_errors = false;
    let span = |node: &Node| (node.start, node.end);

    if root.local() != "controlfile" {
        push_issue(
            &mut issues,
            &mut has_errors,
            span(root),
            format!("unexpected XML root element {}", root.name),
            false,
        );
    }
    let version = root.attr("version").unwrap_or_default().to_owned();
    let bltx_version = root.attr("bltxversion").unwrap_or_default().to_owned();
    let bbl_version = match bltx_version.as_str() {
        "3.21" => "3.3".to_owned(),
        _ => {
            push_issue(
                &mut issues,
                &mut has_errors,
                span(root),
                format!(
                    "unsupported biblatex control file version {bltx_version:?} (BibLaTeX 3.21 is supported)"
                ),
                false,
            );
            "3.3".to_owned()
        }
    };

    let presort = root
        .child("presort")
        .map(|node| node.text.trim().to_owned())
        .unwrap_or_else(|| "mm".to_owned());
    let mut global_sorting_template = None;
    for options in root.children_named("options") {
        if options.attr("component") != Some("biblatex") || options.attr("type") != Some("global") {
            continue;
        }
        for option in options.children_named("option") {
            let Some(key) = option.child("key") else {
                continue;
            };
            if key.text.trim() != "sortingtemplatename" {
                continue;
            }
            if let Some(value) = option.child("value") {
                let value = value.text.trim();
                if !value.is_empty() {
                    global_sorting_template = Some(value.to_owned());
                }
            }
        }
    }
    let mut fields = HashMap::new();
    let mut field_order = Vec::new();
    let mut entry_types = HashSet::new();
    let datamodel = root.child("datamodel");
    if let Some(datamodel) = datamodel {
        if let Some(entrytypes) = datamodel.child("entrytypes") {
            for entry in entrytypes.children_named("entrytype") {
                let name = entry.text.trim().to_ascii_lowercase();
                if !name.is_empty() {
                    entry_types.insert(name);
                }
            }
        }
        if let Some(field_list) = datamodel.child("fields") {
            for field in field_list.children_named("field") {
                let name = field.text.trim().to_ascii_lowercase();
                if name.is_empty() {
                    continue;
                }
                let spec = FieldSpec {
                    name: name.clone(),
                    fieldtype: field.attr("fieldtype").unwrap_or("field").to_owned(),
                    datatype: field.attr("datatype").unwrap_or("literal").to_owned(),
                    skip_output: field.attr("skip_output") == Some("true"),
                };
                if !fields.contains_key(&name) {
                    field_order.push(name.clone());
                }
                fields.insert(name, spec);
            }
        }
    } else {
        push_issue(
            &mut issues,
            &mut has_errors,
            span(root),
            "BCF control file has no datamodel".into(),
            false,
        );
    }

    let mut datafield_sets = HashMap::new();
    for set in root.children_named("datafieldset") {
        let Some(name) = set.attr("name") else {
            continue;
        };
        let mut members = Vec::new();
        for member in set.children_named("member") {
            if let Some(field) = member.attr("field") {
                let field = field.trim().to_ascii_lowercase();
                if !field.is_empty() && !members.contains(&field) {
                    members.push(field);
                }
            }
            let fieldtype = member.attr("fieldtype");
            let datatype = member.attr("datatype");
            if fieldtype.is_some() || datatype.is_some() {
                for field_name in &field_order {
                    let Some(spec) = fields.get(field_name) else {
                        continue;
                    };
                    if fieldtype.is_some_and(|value| value != spec.fieldtype) {
                        continue;
                    }
                    if datatype.is_some_and(|value| value != spec.datatype) {
                        continue;
                    }
                    if !members.contains(field_name) {
                        members.push(field_name.clone());
                    }
                }
            }
        }
        datafield_sets.insert(name.to_ascii_lowercase(), members);
    }

    let mut maps = Vec::new();
    if let Some(sourcemap) = root.child("sourcemap") {
        for maps_node in sourcemap.children_named("maps") {
            let datatype = maps_node.attr("datatype").unwrap_or("bibtex");
            if datatype != "bibtex" {
                continue;
            }
            let mut group_overwrite = false;
            let mut group_unsupported = false;
            for (key, value) in &maps_node.attrs {
                match key.as_str() {
                    "datatype" | "level" => {}
                    "map_overwrite" => group_overwrite = parse_bool(value),
                    other => {
                        issues.push(Issue {
                            span: (maps_node.start, maps_node.end),
                            message: format!(
                                "unsupported BCF source map attribute {other:?}; maps skipped"
                            ),
                            warning: true,
                        });
                        group_unsupported = true;
                    }
                }
            }
            for map in maps_node.children_named("map") {
                let mut steps = Vec::new();
                let mut unsupported = group_unsupported;
                let mut map_overwrite = None;
                let mut foreach = None;
                let mut refsection = None;
                for (key, value) in &map.attrs {
                    match key.as_str() {
                        "map_overwrite" => map_overwrite = Some(parse_bool(value)),
                        "map_foreach" => foreach = Some(value.clone()),
                        "refsection" => match value.trim().parse::<usize>() {
                            Ok(number) => refsection = Some(number),
                            Err(_) => {
                                issues.push(Issue {
                                    span: (map.start, map.end),
                                    message: format!(
                                        "invalid BCF source map refsection {value:?}; map skipped"
                                    ),
                                    warning: true,
                                });
                                unsupported = true;
                            }
                        },
                        other => {
                            issues.push(Issue {
                                span: (map.start, map.end),
                                message: format!(
                                    "unsupported BCF source map attribute {other:?}; map skipped"
                                ),
                                warning: true,
                            });
                            unsupported = true;
                        }
                    }
                }
                let mut per_type = Vec::new();
                let mut per_nottype = Vec::new();
                let mut per_datasource = Vec::new();
                for child in &map.children {
                    match child.local() {
                        "map_step" => match parse_map_step(child, &mut issues) {
                            Some(parsed) => steps.push(parsed),
                            None => unsupported = true,
                        },
                        "per_type" => {
                            let value = child.text.trim().to_ascii_lowercase();
                            if !value.is_empty() {
                                per_type.push(value);
                            }
                        }
                        "per_nottype" => {
                            let value = child.text.trim().to_ascii_lowercase();
                            if !value.is_empty() {
                                per_nottype.push(value);
                            }
                        }
                        "per_datasource" => {
                            let value = child.text.trim().to_owned();
                            if !value.is_empty() {
                                per_datasource.push(value);
                            }
                        }
                        other => {
                            issues.push(Issue {
                                span: (child.start, child.end),
                                message: format!(
                                    "unsupported BCF source map element {other:?}; map skipped"
                                ),
                                warning: true,
                            });
                            unsupported = true;
                        }
                    }
                }
                if foreach.as_deref().is_some_and(uses_map_uniq)
                    || steps.iter().any(map_step_uses_uniq)
                {
                    issues.push(Issue {
                        span: (map.start, map.end),
                        message: "unsupported BCF source map variable $MAPUNIQ; map skipped".into(),
                        warning: true,
                    });
                    unsupported = true;
                }
                maps.push(SourceMap {
                    steps,
                    unsupported,
                    overwrite: map_overwrite.unwrap_or(group_overwrite),
                    foreach,
                    refsection,
                    per_type,
                    per_nottype,
                    per_datasource,
                });
            }
        }
    }

    let mut datasources = Vec::new();
    for bibdata in root.children_named("bibdata") {
        let section = bibdata
            .attr("section")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        for source in bibdata.children_named("datasource") {
            let path = source.text.trim().to_owned();
            if path.is_empty() {
                push_issue(
                    &mut issues,
                    &mut has_errors,
                    span(source),
                    "BCF bibdata datasource is empty".into(),
                    false,
                );
                continue;
            }
            datasources.push(DataSource {
                section,
                path,
                datatype: source.attr("datatype").unwrap_or_default().to_owned(),
                kind: source.attr("type").unwrap_or_default().to_owned(),
                glob: source.attr("glob") == Some("true"),
                span: span(source),
            });
        }
    }

    let mut citekeys = Vec::new();
    let mut section_numbers = BTreeSet::new();
    let section_nodes: Vec<_> = root.children_named("section").collect();
    for section_node in section_nodes {
        let section = section_node
            .attr("number")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        section_numbers.insert(section);
        for citekey in section_node.children_named("citekey") {
            let key = citekey.text.trim().to_owned();
            if key.is_empty() {
                push_issue(
                    &mut issues,
                    &mut has_errors,
                    span(citekey),
                    "BCF citekey is empty".into(),
                    false,
                );
                continue;
            }
            let mut parse_order = |name: &str, default: u32| {
                let value = citekey.attr(name).unwrap_or_default();
                match value.trim().parse::<u32>() {
                    Ok(number) => number,
                    Err(_) => {
                        if !value.trim().is_empty() {
                            push_issue(
                                &mut issues,
                                &mut has_errors,
                                span(citekey),
                                format!("invalid BCF citekey {name} {value:?}; using {default}"),
                                true,
                            );
                        }
                        default
                    }
                }
            };
            citekeys.push(Citekey {
                section,
                key,
                order: parse_order("order", 0),
                intorder: parse_order("intorder", 0),
                nocite: matches!(citekey.attr("nocite"), Some("1") | Some("true")),
                span: span(citekey),
            });
        }
    }

    let mut sorting_templates = HashMap::new();
    for template in root.children_named("sortingtemplate") {
        let Some(name) = template.attr("name") else {
            continue;
        };
        let mut passes = Vec::new();
        for sort in template.children_named("sort") {
            let mut items: Vec<(usize, SortItem)> = Vec::new();
            for (index, item) in sort.children_named("sortitem").enumerate() {
                let order = item
                    .attr("order")
                    .and_then(|value| value.trim().parse::<usize>().ok())
                    .unwrap_or(index);
                let literal = item.attr("literal") == Some("1");
                let field = item.text.trim().to_owned();
                if !field.is_empty() {
                    items.push((order, SortItem { field, literal }));
                }
            }
            items.sort_by_key(|(order, _)| *order);
            passes.push(SortPass {
                items: items.into_iter().map(|(_, item)| item).collect(),
            });
        }
        sorting_templates.insert(name.to_owned(), passes);
    }

    let mut datalists = Vec::new();
    for datalist in root.children_named("datalist") {
        let Some(name) = datalist.attr("name") else {
            push_issue(
                &mut issues,
                &mut has_errors,
                span(datalist),
                "BCF datalist has no name".into(),
                false,
            );
            continue;
        };
        let section = datalist
            .attr("section")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        let mut filters = Vec::new();
        for child in &datalist.children {
            match child.local() {
                "filter" => {
                    if let Some(filter) = parse_filter(child, &mut issues) {
                        filters.push(FilterGroup {
                            filters: vec![filter],
                        });
                    }
                }
                "filteror" => {
                    let group: Vec<DataListFilter> = child
                        .children_named("filter")
                        .filter_map(|node| parse_filter(node, &mut issues))
                        .collect();
                    if !group.is_empty() {
                        filters.push(FilterGroup { filters: group });
                    }
                }
                _ => {}
            }
        }
        datalists.push(DataList {
            section,
            name: name.to_owned(),
            list_type: datalist.attr("type").unwrap_or("entry").to_owned(),
            sorting_template: datalist
                .attr("sortingtemplatename")
                .unwrap_or_default()
                .to_owned(),
            sorting_name_key_template: datalist
                .attr("sortingnamekeytemplatename")
                .unwrap_or("global")
                .to_owned(),
            label_prefix: datalist.attr("labelprefix").unwrap_or_default().to_owned(),
            unique_name_template: datalist
                .attr("uniquenametemplatename")
                .unwrap_or("global")
                .to_owned(),
            label_alpha_name_template: datalist
                .attr("labelalphanametemplatename")
                .unwrap_or("global")
                .to_owned(),
            name_hash_template: datalist
                .attr("namehashtemplatename")
                .unwrap_or("global")
                .to_owned(),
            filters,
        });
    }

    Parsed {
        control: BcfControl {
            version,
            bbl_version,
            presort,
            fields,
            datafield_sets,
            entry_types,
            maps,
            datasources,
            citekeys,
            sorting_templates,
            datalists,
            section_numbers,
            global_sorting_template,
        },
        issues,
    }
}

fn push_issue(
    issues: &mut Vec<Issue>,
    has_errors: &mut bool,
    span: (usize, usize),
    message: String,
    warning: bool,
) {
    if !warning {
        *has_errors = true;
    }
    issues.push(Issue {
        span,
        message,
        warning,
    });
}

fn parse_filter(node: &Node, issues: &mut Vec<Issue>) -> Option<DataListFilter> {
    let kind = node.attr("type").unwrap_or_default().trim().to_owned();
    if !matches!(
        kind.as_str(),
        "type"
            | "nottype"
            | "subtype"
            | "notsubtype"
            | "keyword"
            | "notkeyword"
            | "field"
            | "notfield"
    ) {
        issues.push(Issue {
            span: (node.start, node.end),
            message: format!("unsupported BCF datalist filter type {kind:?}; filter ignored"),
            warning: true,
        });
        return None;
    }
    let value = node.text.trim().to_owned();
    if value.is_empty() {
        issues.push(Issue {
            span: (node.start, node.end),
            message: format!("BCF datalist filter {kind:?} has an empty value; filter ignored"),
            warning: true,
        });
        return None;
    }
    Some(DataListFilter { kind, value })
}

fn parse_bool(value: &str) -> bool {
    matches!(value, "1" | "true")
}

fn uses_map_uniq(value: &str) -> bool {
    value.contains("$MAPUNIQ")
}

fn map_step_uses_uniq(step: &MapStep) -> bool {
    [
        step.type_source.as_deref(),
        step.type_target.as_deref(),
        step.field_source.as_deref(),
        step.field_target.as_deref(),
        step.field_set.as_deref(),
        step.field_value.as_deref(),
        step.notfield.as_deref(),
        step.replace.as_deref(),
        step.regex_match
            .as_ref()
            .map(|regex| regex.pattern.as_str()),
    ]
    .into_iter()
    .flatten()
    .any(uses_map_uniq)
        || step
            .fixed_matches
            .as_ref()
            .is_some_and(|fixed| fixed.values.iter().any(|value| uses_map_uniq(value)))
}

fn parse_map_step(step: &Node, issues: &mut Vec<Issue>) -> Option<MapStep> {
    let mut parsed = MapStep::default();
    let mut map_match = None;
    let mut map_matchi = None;
    let mut map_notmatch = None;
    let mut map_notmatchi = None;
    let mut map_matches = None;
    let mut map_matchesi = None;
    for (key, value) in &step.attrs {
        match key.as_str() {
            "map_type_source" => parsed.type_source = Some(value.clone()),
            "map_type_target" => parsed.type_target = Some(value.clone()),
            "map_field_source" => parsed.field_source = Some(value.clone()),
            "map_field_target" => parsed.field_target = Some(value.clone()),
            "map_field_set" => parsed.field_set = Some(value.clone()),
            "map_field_value" => parsed.field_value = Some(value.clone()),
            "map_notfield" => parsed.notfield = Some(value.clone()),
            "map_null" => parsed.null = parse_bool(value),
            "map_origfieldval" => parsed.origfieldval = parse_bool(value),
            "map_origfield" => parsed.origfield = parse_bool(value),
            "map_origentrytype" => parsed.origentrytype = parse_bool(value),
            "map_append" => parsed.append = parse_bool(value),
            "map_appendstrict" => parsed.appendstrict = parse_bool(value),
            "map_entry_null" => parsed.entry_null = parse_bool(value),
            "map_entrykey_cited" => parsed.entrykey_cited = parse_bool(value),
            "map_entrykey_nocited" => parsed.entrykey_nocited = parse_bool(value),
            "map_entrykey_citedornocited" => {
                parsed.entrykey_citedornocited = parse_bool(value);
            }
            "map_entrykey_allnocited" => parsed.entrykey_allnocited = parse_bool(value),
            "map_entrykey_starnocited" => parsed.entrykey_starnocited = parse_bool(value),
            "map_final" => parsed.final_step = parse_bool(value),
            "map_overwrite" => parsed.overwrite = Some(parse_bool(value)),
            "map_match" => map_match = Some(value.clone()),
            "map_matchi" => map_matchi = Some(value.clone()),
            "map_notmatch" => map_notmatch = Some(value.clone()),
            "map_notmatchi" => map_notmatchi = Some(value.clone()),
            "map_matches" => map_matches = Some(value.clone()),
            "map_matchesi" => map_matchesi = Some(value.clone()),
            "map_replace" => parsed.replace = Some(value.clone()),
            other => {
                issues.push(Issue {
                    span: (step.start, step.end),
                    message: format!("unsupported BCF source map attribute {other:?}; map skipped"),
                    warning: true,
                });
                return None;
            }
        }
    }

    let mut pattern = map_match;
    let mut negated = false;
    let mut case_insensitive = false;
    if map_notmatch.is_some() || map_notmatchi.is_some() {
        pattern = map_notmatch.or(map_notmatchi.clone());
        negated = true;
    }
    if map_matchi.is_some() || map_notmatchi.is_some() {
        pattern = map_matchi.or(map_notmatchi);
        case_insensitive = true;
    }
    if let Some(pattern) = pattern
        && !pattern.is_empty()
    {
        match Regex::compile(&pattern, case_insensitive) {
            Ok(regex) => {
                parsed.regex_match = Some(RegexMatch {
                    regex,
                    pattern,
                    case_insensitive,
                    negated,
                });
            }
            Err(message) => {
                issues.push(Issue {
                    span: (step.start, step.end),
                    message: format!(
                        "unsupported BCF source map expression {pattern:?}: {message}; map skipped"
                    ),
                    warning: true,
                });
                return None;
            }
        }
    }

    let mut fixed = map_matches;
    let mut fixed_case_insensitive = false;
    if let Some(matches) = map_matchesi {
        fixed = Some(matches);
        fixed_case_insensitive = true;
    }
    if let Some(matches) = fixed
        && !matches.is_empty()
    {
        let values = split_fixed_list(&matches);
        if !values.is_empty() {
            parsed.fixed_matches = Some(FixedMatches {
                values,
                case_insensitive: fixed_case_insensitive,
            });
        }
    }
    Some(parsed)
}
