//! Selected-scope pipe and fitting takeoff (TAKEOFF).
//!
//! The first mobile takeoff pass deliberately reports every measured length,
//! including unclassified lengths, instead of guessing a DN or silently
//! dropping geometry. It walks nested block references and MINSERT arrays.
//! Classification checks the entity layer, then the nearest block/attribute
//! metadata, then nearby DN text labels.

use crate::app::{Message, OpenCADStudio};
use document::{Document, Entity, EntityType, Handle};
use document::types::Transform;
use iced::Task;
use ocs_model::entities::{block_ref, curve, insert::BlockScalePolicy};
use std::collections::{BTreeMap, BTreeSet, HashSet};

const MAX_BLOCK_DEPTH: usize = 32;
const MAX_VISITED_ENTITIES: usize = 100_000;
const LABEL_SEARCH_HEIGHTS: f64 = 12.0;

#[derive(Default)]
struct Takeoff {
    pipes: Vec<PipeRun>,
    labels: Vec<DnLabel>,
    fittings: BTreeMap<String, usize>,
    warnings: Vec<String>,
    visited: usize,
}

struct PipeRun {
    length: f64,
    samples: Vec<[f64; 3]>,
    layer: String,
    hints: Vec<Vec<String>>,
}

struct DnLabel {
    dn: String,
    position: [f64; 3],
    height: f64,
}

#[derive(Default)]
struct Totals {
    by_dn: BTreeMap<String, f64>,
    unclassified: f64,
    ambiguous: f64,
    pipe_count: usize,
    unclassified_count: usize,
    ambiguous_count: usize,
}

fn dn_tokens(value: &str) -> BTreeSet<String> {
    let upper = value.to_ascii_uppercase();
    let bytes = upper.as_bytes();
    let mut found = BTreeSet::new();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'D' && bytes[i + 1] == b'N' {
            let mut j = i + 2;
            while j < bytes.len()
                && matches!(bytes[j], b' ' | b'\t' | b'_' | b'-' | b':' | b'=')
            {
                j += 1;
            }
            let start = j;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > start {
                found.insert(format!("DN{}", &upper[start..j]));
                i = j;
                continue;
            }
        }
        i += 1;
    }
    found
}

fn pipe_candidate(entity: &EntityType) -> bool {
    matches!(
        entity,
        EntityType::Line(_)
            | EntityType::Arc(_)
            | EntityType::LwPolyline(_)
            | EntityType::Polyline(_)
            | EntityType::Polyline2D(_)
            | EntityType::Polyline3D(_)
            | EntityType::Spline(_)
    )
}

fn measure_entity(entity: &EntityType) -> Option<(f64, Vec<[f64; 3]>)> {
    if !pipe_candidate(entity) {
        return None;
    }
    if let Some(planar) = curve::entity_curve(entity) {
        let length = planar.length();
        if !length.is_finite() || length <= 1.0e-9 {
            return None;
        }
        let samples = [0.1, 0.3, 0.5, 0.7, 0.9]
            .into_iter()
            .map(|t| planar.point_at(t))
            .collect();
        return Some((length, samples));
    }
    let spatial = match entity {
        EntityType::Polyline(polyline) => {
            let points: Vec<[f64; 3]> = polyline
                .vertices
                .iter()
                .map(|vertex| {
                    [
                        vertex.location.x,
                        vertex.location.y,
                        vertex.location.z,
                    ]
                })
                .collect();
            ocs_geom::space::ArcLengthCurve3::from_polyline(
                &points,
                polyline.flags.is_closed(),
            )?
        }
        _ => curve::entity_spatial_measurement(entity)?,
    };
    let length = spatial.length();
    if !length.is_finite() || length <= 1.0e-9 {
        return None;
    }
    let samples = [0.1, 0.3, 0.5, 0.7, 0.9]
        .into_iter()
        .map(|t| spatial.point_at(t))
        .collect();
    Some((length, samples))
}

fn position_distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn instance_offsets(
    insert: &document::entities::Insert,
    takeoff: &mut Takeoff,
) -> Vec<[f64; 3]> {
    let offsets = block_ref::array_offsets(insert);
    let requested = insert.instance_count();
    if requested > offsets.len() {
        takeoff.warnings.push(format!(
            "图块 {} 请求 {} 个阵列实例，当前安全限制只统计 {} 个。",
            insert.block_name,
            requested,
            offsets.len()
        ));
    }
    offsets
}

fn insert_hints(insert: &document::entities::Insert) -> Vec<String> {
    let mut hints = vec![insert.block_name.clone()];
    // Layer 0 content inherits the containing INSERT's layer in common CAD
    // workflows; retain it as metadata for DN classification.
    if !insert.common.layer.trim().is_empty() {
        hints.push(insert.common.layer.clone());
    }
    for attribute in &insert.attributes {
        if !attribute.tag.trim().is_empty() {
            hints.push(attribute.tag.clone());
        }
        if !attribute.value.trim().is_empty() {
            hints.push(attribute.value.clone());
        }
    }
    hints
}

fn add_text_label(entity: &EntityType, transform: &Transform, takeoff: &mut Takeoff) {
    let (value, position, height) = match entity {
        EntityType::Text(text) => (
            text.value.as_str(),
            text.insertion_point,
            text.height,
        ),
        EntityType::MText(text) => (
            text.value.as_str(),
            text.insertion_point,
            text.height,
        ),
        _ => return,
    };
    let dns = dn_tokens(value);
    if dns.len() != 1 {
        return;
    }
    let mut placed = entity.clone();
    placed.apply_transform(transform);
    let (position, height) = match &placed {
        EntityType::Text(text) => (text.insertion_point, text.height),
        EntityType::MText(text) => (text.insertion_point, text.height),
        _ => (position, height),
    };
    takeoff.labels.push(DnLabel {
        dn: dns.into_iter().next().unwrap_or_default(),
        position: [position.x, position.y, position.z],
        height: height.abs(),
    });
}

fn collect_leaf(
    entity: &EntityType,
    transform: &Transform,
    hints: &[Vec<String>],
    takeoff: &mut Takeoff,
) {
    if takeoff.visited >= MAX_VISITED_ENTITIES {
        return;
    }
    takeoff.visited += 1;

    let mut placed = entity.clone();
    placed.apply_transform(transform);

    if pipe_candidate(&placed) {
        if let Some((length, samples)) = measure_entity(&placed) {
            takeoff.pipes.push(PipeRun {
                length,
                samples,
                layer: placed.common().layer.clone(),
                hints: hints.to_vec(),
            });
        }
    }
    add_text_label(entity, transform, takeoff);
}

fn walk_block(
    document: &Document,
    block_name: &str,
    parent_transform: &Transform,
    hints: &[Vec<String>],
    depth: usize,
    active_blocks: &mut HashSet<Handle>,
    takeoff: &mut Takeoff,
) {
    if depth > MAX_BLOCK_DEPTH {
        takeoff.warnings.push(format!("嵌套图块超过 {} 层，已停止继续展开。", MAX_BLOCK_DEPTH));
        return;
    }
    if takeoff.visited >= MAX_VISITED_ENTITIES {
        takeoff.warnings.push(format!("统计对象超过 {} 个，已触发安全上限。", MAX_VISITED_ENTITIES));
        return;
    }
    let Some(record) = block_ref::block_record_by_name(document, block_name) else {
        takeoff.warnings.push(format!("找不到图块定义：{block_name}"));
        return;
    };
    if !active_blocks.insert(record.handle) {
        takeoff.warnings.push(format!("检测到循环嵌套图块：{block_name}"));
        return;
    }

    for handle in &record.entity_handles {
        if takeoff.visited >= MAX_VISITED_ENTITIES {
            break;
        }
        let Some(entity) = document.get_entity(*handle) else {
            continue;
        };
        match entity {
            EntityType::Insert(insert) => {
                if takeoff.visited >= MAX_VISITED_ENTITIES {
                    takeoff.warnings.push(format!(
                        "统计对象超过 {} 个，已触发安全上限。",
                        MAX_VISITED_ENTITIES
                    ));
                    break;
                }
                takeoff.visited += 1;
                let offsets = instance_offsets(insert, takeoff);
                if offsets.is_empty() {
                    continue;
                }
                *takeoff.fittings.entry(insert.block_name.clone()).or_default() += offsets.len();
                let mut child_hints = hints.to_vec();
                child_hints.push(insert_hints(insert));
                for offset in offsets {
                    let child = block_ref::insert_instance_transform(
                        document,
                        insert,
                        offset,
                        1.0,
                        BlockScalePolicy::FromInsert,
                    );
                    let world = child.then(parent_transform);
                    walk_block(
                        document,
                        &insert.block_name,
                        &world,
                        &child_hints,
                        depth + 1,
                        active_blocks,
                        takeoff,
                    );
                }
            }
            _ => collect_leaf(entity, parent_transform, hints, takeoff),
        }
    }
    active_blocks.remove(&record.handle);
}

fn classify_from_metadata(layer: &str, hints: &[Vec<String>]) -> Option<Result<String, Vec<String>>> {
    let layer_dns = dn_tokens(layer);
    if !layer_dns.is_empty() {
        return Some(if layer_dns.len() == 1 {
            Ok(layer_dns.into_iter().next().unwrap_or_default())
        } else {
            Err(layer_dns.into_iter().collect())
        });
    }
    for level in hints.iter().rev() {
        let dns: BTreeSet<String> = level.iter().flat_map(|value| dn_tokens(value)).collect();
        if !dns.is_empty() {
            return Some(if dns.len() == 1 {
                Ok(dns.into_iter().next().unwrap_or_default())
            } else {
                Err(dns.into_iter().collect())
            });
        }
    }
    None
}

fn classify_nearby(samples: &[[f64; 3]], labels: &[DnLabel]) -> Option<Result<String, Vec<String>>> {
    let mut best_distance = f64::INFINITY;
    let mut best_dns = BTreeSet::new();
    for label in labels {
        let radius = label.height * LABEL_SEARCH_HEIGHTS;
        if !radius.is_finite() || radius <= 0.0 {
            continue;
        }
        let distance = samples
            .iter()
            .map(|point| position_distance(*point, label.position))
            .fold(f64::INFINITY, f64::min);
        if distance > radius {
            continue;
        }
        if !best_distance.is_finite() {
            best_distance = distance;
            best_dns.insert(label.dn.clone());
            continue;
        }
        let tolerance = (best_distance * 1.0e-6).max(1.0e-6);
        if distance + tolerance < best_distance {
            best_distance = distance;
            best_dns.clear();
            best_dns.insert(label.dn.clone());
        } else if (distance - best_distance).abs() <= tolerance {
            best_dns.insert(label.dn.clone());
        }
    }
    if best_dns.is_empty() {
        None
    } else if best_dns.len() == 1 {
        Some(Ok(best_dns.into_iter().next().unwrap_or_default()))
    } else {
        Some(Err(best_dns.into_iter().collect()))
    }
}

fn metres_per_unit(insertion_units: i16) -> Option<f64> {
    Some(match insertion_units {
        1 => 0.0254,                   // inches
        2 => 0.3048,                   // feet
        3 => 1609.344,                 // miles
        4 => 0.001,                    // millimetres
        5 => 0.01,                     // centimetres
        6 => 1.0,                      // metres
        7 => 1000.0,                   // kilometres
        8 => 2.54e-8,                  // microinches
        9 => 2.54e-5,                  // mils
        10 => 0.9144,                  // yards
        11 => 1.0e-10,                 // angstroms
        12 => 1.0e-9,                  // nanometres
        13 => 1.0e-6,                  // microns
        14 => 0.1,                     // decimetres
        15 => 10.0,                    // decametres
        16 => 100.0,                   // hectometres
        17 => 1.0e9,                   // gigametres
        18 => 149_597_870_700.0,       // astronomical units
        19 => 9.460_730_472e15,        // light years
        20 => 3.085_677_581_491_367e16,// parsecs
        _ => return None,              // unitless / unknown
    })
}

fn fitting_kind(name: &str) -> &'static str {
    let upper = name.to_ascii_uppercase();
    if upper.contains("ELBOW") || upper.contains("BEND") || name.contains("弯头") {
        "弯头"
    } else if upper.contains("TEE") || name.contains("三通") {
        "三通"
    } else if upper.contains("CROSS") || name.contains("四通") {
        "四通"
    } else if upper.contains("REDUCER") || upper.contains("REDUCTION") || name.contains("异径") {
        "异径管"
    } else if upper.contains("FLANGE") || name.contains("法兰") {
        "法兰"
    } else if upper.contains("VALVE") || name.contains("阀门") {
        "阀门"
    } else if upper.contains("UNION") || name.contains("活接") {
        "活接"
    } else if upper.contains("COUPLING") || upper.contains("SOCKET") || name.contains("管箍") {
        "管箍/套筒"
    } else if upper.contains("CAP") || upper.contains("PLUG") || name.contains("管帽") {
        "管帽/堵头"
    } else if upper.contains("SPRINKLER") || name.contains("喷头") {
        "喷头"
    } else if upper.contains("HANGER") || upper.contains("SUPPORT") || name.contains("支架") {
        "支吊架"
    } else {
        "其他图块"
    }
}

fn unit_name(insertion_units: i16) -> &'static str {
    match insertion_units {
        1 => "英寸",
        2 => "英尺",
        3 => "英里",
        4 => "毫米",
        5 => "厘米",
        6 => "米",
        7 => "千米",
        8 => "微英寸",
        9 => "密耳",
        10 => "码",
        11 => "埃",
        12 => "纳米",
        13 => "微米",
        14 => "分米",
        15 => "十米",
        16 => "百米",
        17 => "十亿米",
        18 => "天文单位",
        19 => "光年",
        20 => "秒差距",
        _ => "图纸单位（未设置 INSUNITS）",
    }
}

fn make_report(document: &Document, handles: &[Handle]) -> String {
    let mut takeoff = Takeoff::default();
    let identity = Transform::identity();
    for handle in handles {
        let Some(entity) = document.get_entity(*handle) else {
            continue;
        };
        match entity {
            EntityType::Insert(insert) => {
                let offsets = instance_offsets(insert, &mut takeoff);
                *takeoff.fittings.entry(insert.block_name.clone()).or_default() += offsets.len();
                let hints = vec![insert_hints(insert)];
                let mut active = HashSet::new();
                for offset in offsets {
                    let root = block_ref::insert_instance_transform(
                        document,
                        insert,
                        offset,
                        1.0,
                        BlockScalePolicy::FromInsert,
                    );
                    walk_block(
                        document,
                        &insert.block_name,
                        &root,
                        &hints,
                        0,
                        &mut active,
                        &mut takeoff,
                    );
                }
            }
            _ => collect_leaf(entity, &identity, &[], &mut takeoff),
        }
    }

    let mut totals = Totals::default();
    for pipe in &takeoff.pipes {
        totals.pipe_count += 1;
        let classification = classify_from_metadata(&pipe.layer, &pipe.hints)
            .or_else(|| classify_nearby(&pipe.samples, &takeoff.labels));
        match classification {
            Some(Ok(dn)) => *totals.by_dn.entry(dn).or_default() += pipe.length,
            Some(Err(_)) => {
                totals.ambiguous += pipe.length;
                totals.ambiguous_count += 1;
            }
            None => {
                totals.unclassified += pipe.length;
                totals.unclassified_count += 1;
            }
        }
    }

    let units = document.header.insertion_units;
    let factor = metres_per_unit(units);
    let mut lines = vec![
        "──────── 管线算量结果 ────────".to_string(),
        format!("统计对象：{} 个；识别到管线几何：{} 段", handles.len(), totals.pipe_count),
        format!("图纸单位：{}（INSUNITS={units}）", unit_name(units)),
    ];
    if totals.by_dn.is_empty() && totals.unclassified_count + totals.ambiguous_count == 0 {
        lines.push("当前选择范围内没有识别到可计长的管线中心线。".into());
    }
    for (dn, length) in totals.by_dn {
        if let Some(factor) = factor {
            lines.push(format!("{dn}：{:.3} m（{length:.3} 图纸单位）", length * factor));
        } else {
            lines.push(format!("{dn}：{length:.3} 图纸单位（未自动换算为米）"));
        }
    }
    if totals.unclassified_count > 0 {
        let value = factor
            .map(|factor| format!("{:.3} m / {:.3} 图纸单位", totals.unclassified * factor, totals.unclassified))
            .unwrap_or_else(|| format!("{:.3} 图纸单位", totals.unclassified));
        lines.push(format!("未识别管径：{value}（{} 段）", totals.unclassified_count));
    }
    if totals.ambiguous_count > 0 {
        let value = factor
            .map(|factor| format!("{:.3} m / {:.3} 图纸单位", totals.ambiguous * factor, totals.ambiguous))
            .unwrap_or_else(|| format!("{:.3} 图纸单位", totals.ambiguous));
        lines.push(format!("管径标记冲突：{value}（{} 段，需人工核对）", totals.ambiguous_count));
    }
    if !takeoff.fittings.is_empty() {
        lines.push("图块 / 管件候选统计：".into());
        for (name, count) in takeoff.fittings {
            lines.push(format!("  {}（{name}）：{count} 个", fitting_kind(&name)));
        }
    }
    if !takeoff.warnings.is_empty() {
        lines.push("注意：".into());
        for warning in takeoff.warnings {
            lines.push(format!("  {warning}"));
        }
    }
    lines.push("说明：按所选对象递归统计块内线、圆弧、多段线和样条线；管径优先读取图层、图块名和属性，再参考附近 DN 文字。无法确定的长度单独列出，不会猜测。管件按图块名计数，尚未做自定义管件分类映射。".into());
    lines.join("\n")
}

impl OpenCADStudio {
    pub(super) fn dispatch_takeoff(&mut self, cmd: &str, index: usize) -> Option<Task<Message>> {
        let verb = cmd
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_uppercase();
        if !matches!(verb.as_str(), "TAKEOFF" | "QTO" | "管线算量") {
            return None;
        }
        let selected = self.tabs[index].scene.selected_handles_in_order();
        if selected.is_empty() {
            self.command_line.push_output(
                "管线算量：请先框选或点选一个图块/区域，再执行 TAKEOFF（或点击底部“算量”）。",
            );
            return Some(Task::none());
        }
        let report = {
            let document = &self.tabs[index].scene.session.document;
            make_report(document, &selected)
        };
        self.command_line.push_output(&report);
        Some(Task::none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dn_parser_accepts_common_label_styles_and_keeps_multiple_sizes_distinct() {
        assert_eq!(dn_tokens("PIPE-DN25"), BTreeSet::from(["DN25".into()]));
        assert_eq!(dn_tokens("dn 32"), BTreeSet::from(["DN32".into()]));
        assert_eq!(
            dn_tokens("DN25 / DN32"),
            BTreeSet::from(["DN25".into(), "DN32".into()])
        );
        assert!(dn_tokens("DRAIN PIPE").is_empty());
    }

    #[test]
    fn fitting_names_get_common_types_without_hiding_the_source_block_name() {
        assert_eq!(fitting_kind("PIPE_ELBOW_90_DN25"), "弯头");
        assert_eq!(fitting_kind("TEE_DN32"), "三通");
        assert_eq!(fitting_kind("VALVE_DN25"), "阀门");
        assert_eq!(fitting_kind("CUSTOM_PART_01"), "其他图块");
    }

    #[test]
    fn unitless_drawings_are_not_assumed_to_be_metres() {
        assert_eq!(metres_per_unit(0), None);
        assert_eq!(metres_per_unit(4), Some(0.001));
        assert_eq!(metres_per_unit(6), Some(1.0));
        assert_eq!(metres_per_unit(1), Some(0.0254));
    }
}

inventory::submit!(crate::app::commands::AppCommandFamily {
    order: 360,
    dispatch: |app, cmd, index| app.dispatch_takeoff(cmd, index),
});
