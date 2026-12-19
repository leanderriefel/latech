use super::Geometry;
use crate::pdfmark::{
    ActionStep, Annotation, Destination, Link, LinkTarget, PdfMark, SourcePdfMarks,
    StructureDestinationTarget, View,
};
use latech_core::{PdfDestinationView, PdfStructureDestinationTarget, ShippedPdfMark};

pub(super) fn append(
    output: &mut SourcePdfMarks,
    marks: &[ShippedPdfMark],
    geometry: &Geometry,
    page_index: usize,
    reserved_links: &mut std::collections::BTreeMap<u32, u32>,
) -> Result<(), String> {
    let point = |x, y| -> Result<_, String> {
        let (x, y) = geometry.position(x, y)?;
        Ok((geometry.paper(x).value(), geometry.paper(y).value()))
    };
    for mark in marks {
        output.marks.push(match mark {
            ShippedPdfMark::Destination {
                name,
                point_sp: [x, y],
                view,
                ..
            } => PdfMark::Destination(
                name.to_vec(),
                Destination {
                    page_index,
                    view: destination_view(view, [*x, *y], &point)?,
                },
            ),
            ShippedPdfMark::NumericDestination {
                number,
                point_sp: [x, y],
                view,
                ..
            } => PdfMark::NumericDestination(
                *number,
                Destination {
                    page_index,
                    view: destination_view(view, [*x, *y], &point)?,
                },
            ),
            ShippedPdfMark::StructureDestination {
                key,
                target,
                point_sp: [x, y],
                view,
                ..
            } => PdfMark::StructureDestination {
                key: key.clone(),
                target: match target {
                    PdfStructureDestinationTarget::Object(object) => {
                        StructureDestinationTarget::SourceObject(*object)
                    }
                    PdfStructureDestinationTarget::FirstPage => {
                        StructureDestinationTarget::Page(page_index)
                    }
                },
                view: destination_view(view, [*x, *y], &point)?,
            },
            ShippedPdfMark::Link {
                rect_sp: [left, top, right, bottom],
                link,
                ..
            } => {
                let (left, bottom) = point(*left, *bottom)?;
                let (right, top) = point(*right, *top)?;
                let target = LinkTarget::from_core(&link.target);
                PdfMark::Link(Box::new(Link {
                    rect: [left, bottom, right, top],
                    subtype: link.subtype,
                    border: link.border,
                    color: link.color,
                    highlight: link.highlight,
                    flags: link.flags,
                    target,
                    contents: link.contents.as_ref().map(|bytes| bytes.to_vec()),
                    struct_parent: link.struct_parent,
                    structure: link.structure.clone(),
                    action_structure: link.action_structure.clone(),
                    named_action_structure: None,
                    action_has_type: false,
                    action_next: link
                        .action_next
                        .iter()
                        .cloned()
                        .map(ActionStep::Core)
                        .collect(),
                    entries: link.entries.clone(),
                    additional_actions: link.additional_actions.clone(),
                    annotation: None,
                    // Only the first shipped segment owns the source number, even in copied boxes.
                    reserved_id: reserved_links.remove(&link.source_id),
                }))
            }
            ShippedPdfMark::Annotation {
                rect_sp: [left, top, right, bottom],
                annotation,
                ..
            } => {
                let (left, bottom) = point(*left, *bottom)?;
                let (right, top) = point(*right, *top)?;
                PdfMark::Annotation(Annotation {
                    reserved_id: reserved_links.remove(&annotation.source_id),
                    rect: [left, bottom, right, top],
                    annotation: std::rc::Rc::clone(annotation),
                })
            }
            ShippedPdfMark::Thread {
                rect_sp: [left, top, right, bottom],
                bead,
                ..
            } => {
                let (left, bottom) = point(*left, *bottom)?;
                let (right, top) = point(*right, *top)?;
                PdfMark::ThreadBead {
                    page_index,
                    rect: [left, bottom, right, top],
                    bead: std::rc::Rc::clone(bead),
                }
            }
        });
    }
    Ok(())
}

fn destination_view(
    view: &PdfDestinationView,
    [x, y]: [i64; 2],
    point: &impl Fn(i64, i64) -> Result<(f64, f64), String>,
) -> Result<View, String> {
    Ok(match view {
        PdfDestinationView::Xyz { zoom } => {
            let (x, y) = point(x, y)?;
            View::Xyz([Some(x), Some(y), zoom.map(zoom_factor)])
        }
        PdfDestinationView::Fit => View::Fit,
        PdfDestinationView::FitB => View::FitB,
        PdfDestinationView::FitH => View::FitH(point(x, y)?.1),
        PdfDestinationView::FitV => View::FitV(point(x, y)?.0),
        PdfDestinationView::FitBH => View::FitBH(point(x, y)?.1),
        PdfDestinationView::FitBV => View::FitBV(point(x, y)?.0),
        PdfDestinationView::FitR {
            width,
            height,
            depth,
        } => {
            let right = x
                .checked_add(*width)
                .ok_or("PDF FitR destination overflow")?;
            let top_sp = y
                .checked_sub(*height)
                .ok_or("PDF FitR destination overflow")?;
            let bottom_sp = y
                .checked_add(*depth)
                .ok_or("PDF FitR destination overflow")?;
            let (left, bottom) = point(x, bottom_sp)?;
            let (right, top) = point(right, top_sp)?;
            View::FitR([left, bottom, right, top])
        }
    })
}

// pdfTeX prints the remainder as an unpadded integer after the point.
// For example, "zoom 1050" writes 1.50.
fn zoom_factor(zoom: i64) -> f64 {
    let fraction = zoom % 1000;
    let scale = match fraction {
        0..=9 => 10.,
        10..=99 => 100.,
        _ => 1000.,
    };
    (zoom / 1000) as f64 + fraction as f64 / scale
}
