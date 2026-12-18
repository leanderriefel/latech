use std::collections::{HashMap, HashSet};

use super::xml::Node;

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
    pub null: bool,
    pub final_step: bool,
    pub overwrite: bool,
}

#[derive(Debug, Clone)]
pub(super) struct SourceMap {
    pub steps: Vec<MapStep>,
    pub unsupported: bool,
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

#[derive(Debug, Clone)]
pub(super) struct DataList {
    pub section: usize,
    pub name: String,
    pub sorting_template: String,
}

#[derive(Debug)]
pub(super) struct BcfControl {
    pub version: String,
    pub bbl_version: String,
    pub presort: String,
    pub fields: HashMap<String, FieldSpec>,
    pub entry_types: HashSet<String>,
    pub maps: Vec<SourceMap>,
    pub datasources: Vec<DataSource>,
    pub citekeys: Vec<Citekey>,
    pub sorting_templates: HashMap<String, Vec<SortPass>>,
    pub datalists: Vec<DataList>,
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
    let mut fields = HashMap::new();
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

    let mut maps = Vec::new();
    if let Some(sourcemap) = root.child("sourcemap") {
        for maps_node in sourcemap.children_named("maps") {
            let datatype = maps_node.attr("datatype").unwrap_or("bibtex");
            if datatype != "bibtex" {
                continue;
            }
            for map in maps_node.children_named("map") {
                let mut steps = Vec::new();
                let mut unsupported = false;
                for step in map.children_named("map_step") {
                    match parse_map_step(step, &mut issues) {
                        Some(parsed) => steps.push(parsed),
                        None => {
                            unsupported = true;
                            has_errors |= false;
                        }
                    }
                }
                maps.push(SourceMap { steps, unsupported });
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
    let section_nodes: Vec<_> = root.children_named("section").collect();
    for section_node in section_nodes {
        let section = section_node
            .attr("number")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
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
        datalists.push(DataList {
            section,
            name: name.to_owned(),
            sorting_template: datalist
                .attr("sortingtemplatename")
                .unwrap_or_default()
                .to_owned(),
        });
    }

    Parsed {
        control: BcfControl {
            version,
            bbl_version,
            presort,
            fields,
            entry_types,
            maps,
            datasources,
            citekeys,
            sorting_templates,
            datalists,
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

fn parse_map_step(step: &Node, issues: &mut Vec<Issue>) -> Option<MapStep> {
    let mut parsed = MapStep::default();
    for (key, value) in &step.attrs {
        match key.as_str() {
            "map_type_source" => parsed.type_source = Some(value.to_ascii_lowercase()),
            "map_type_target" => parsed.type_target = Some(value.to_ascii_lowercase()),
            "map_field_source" => parsed.field_source = Some(value.to_ascii_lowercase()),
            "map_field_target" => parsed.field_target = Some(value.to_ascii_lowercase()),
            "map_field_set" => parsed.field_set = Some(value.to_ascii_lowercase()),
            "map_field_value" => parsed.field_value = Some(value.clone()),
            "map_null" => parsed.null = matches!(value.as_str(), "1" | "true"),
            "map_final" => parsed.final_step = matches!(value.as_str(), "1" | "true"),
            "map_overwrite" => parsed.overwrite = matches!(value.as_str(), "1" | "true"),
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
    Some(parsed)
}
