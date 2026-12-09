use dioxus::prelude::*;

use crate::models::{format_cents, StatsOverviewDto, StatsSliceDto};
use crate::ui::icons::Icon;

const DIM_OPTIONS: [(&str, &str); 6] = [
    ("category", "小类"),
    ("parent_category", "大类"),
    ("tag", "标签"),
    ("member", "成员"),
    ("merchant", "商家"),
    ("account", "账户"),
];

#[component]
pub fn StatsPageView(
    year: i32,
    month: u32,
    dimension: String,
    stats: StatsOverviewDto,
    on_prev_month: EventHandler<()>,
    on_next_month: EventHandler<()>,
    on_change_dim: EventHandler<String>,
) -> Element {
    let balance_cents = stats.balance_cents;
    let max_compare = stats
        .expense_total_cents
        .max(stats.income_total_cents)
        .max(balance_cents.abs())
        .max(1);
    let exp_pct = ((stats.expense_total_cents as f64 / max_compare as f64) * 100.0).min(100.0);
    let inc_pct = ((stats.income_total_cents as f64 / max_compare as f64) * 100.0).min(100.0);
    let bal_pct = ((balance_cents.abs() as f64 / max_compare as f64) * 100.0).min(100.0);

    let balance_tip = if balance_cents > 0 {
        "量入为出，精打细算积少成多"
    } else if balance_cents < 0 {
        "本月超支，注意控制消费节奏"
    } else {
        "本月收支平衡"
    };

    let exp_points: Vec<(String, i64)> = stats
        .trend
        .iter()
        .map(|p| (p.label.clone(), p.expense_cents))
        .collect();
    let inc_points: Vec<(String, i64)> = stats
        .trend
        .iter()
        .map(|p| (p.label.clone(), p.income_cents))
        .collect();
    let diff_points: Vec<(String, i64)> = stats
        .trend
        .iter()
        .map(|p| (p.label.clone(), p.income_cents - p.expense_cents))
        .collect();

    rsx! {
        div { class: "month-nav-bar",
            button { class: "month-arrow", onclick: move |_| on_prev_month.call(()),
                Icon { name: "chevron-left", size: 20 }
            }
            span { class: "month-pill", "{year}-{month:02}" }
            button { class: "month-arrow", onclick: move |_| on_next_month.call(()),
                Icon { name: "chevron-right", size: 20 }
            }
        }

        // 1. Expense Card
        div { class: "card",
            div { class: "dim-tabs",
                for (code, label) in DIM_OPTIONS {
                    button {
                        class: if dimension == code { "dim-tab active" } else { "dim-tab" },
                        onclick: move |_| on_change_dim.call(code.to_string()),
                        "{label}"
                    }
                }
            }

            div { class: "donut-row",
                DonutChartSvg {
                    title: "总支出".to_string(),
                    total_cents: stats.expense_total_cents,
                    slices: stats.expense_slices.clone(),
                    empty_color: "#CBD5E1".to_string(),
                }
                div { class: "donut-legend",
                    if stats.expense_slices.is_empty() {
                        div { style: "font-size:13px;color:var(--text-muted);", "暂无支出数据" }
                    } else {
                        for slice in &stats.expense_slices {
                            div { class: "legend-item", key: "exp-{slice.label}",
                                div { class: "legend-left",
                                    span { class: "legend-dot", style: "background:{slice.color};" }
                                    span { style: "white-space:nowrap;overflow:hidden;text-overflow:ellipsis;",
                                        "{slice.label}"
                                    }
                                }
                                strong { "{format_cents(slice.amount_cents)}" }
                            }
                        }
                    }
                }
            }

            div { style: "font-size:13px;font-weight:600;margin:10px 0 6px;color:var(--text);", "逐月支出" }
            SmoothAreaChartSvg {
                chart_id: "exp-grad".to_string(),
                points: exp_points,
                stroke_color: "#E11D48".to_string(),
                show_zero_line: false,
            }
            div { style: "font-size:12px;color:var(--text-muted);margin-top:8px;display:flex;align-items:center;gap:6px;",
                span { class: "legend-dot", style: "background:var(--expense);flex-shrink:0;" }
                "支出 {format_cents(stats.expense_total_cents)}，日均 {format_cents(stats.daily_avg_expense_cents)}，共计{stats.expense_count}笔"
            }
        }

        // 2. Income Card
        div { class: "card",
            div { class: "dim-tabs",
                for (code, label) in DIM_OPTIONS {
                    button {
                        class: if dimension == code { "dim-tab active" } else { "dim-tab" },
                        onclick: move |_| on_change_dim.call(code.to_string()),
                        "{label}"
                    }
                }
            }

            div { class: "donut-row",
                DonutChartSvg {
                    title: "总收入".to_string(),
                    total_cents: stats.income_total_cents,
                    slices: stats.income_slices.clone(),
                    empty_color: "#0D9488".to_string(),
                }
                div { class: "donut-legend",
                    if stats.income_slices.is_empty() {
                        div { style: "font-size:13px;color:var(--text-muted);", "暂无收入数据" }
                    } else {
                        for slice in &stats.income_slices {
                            div { class: "legend-item", key: "inc-{slice.label}",
                                div { class: "legend-left",
                                    span { class: "legend-dot", style: "background:{slice.color};" }
                                    span { style: "white-space:nowrap;overflow:hidden;text-overflow:ellipsis;",
                                        "{slice.label}"
                                    }
                                }
                                strong { "{format_cents(slice.amount_cents)}" }
                            }
                        }
                    }
                }
            }

            div { style: "font-size:13px;font-weight:600;margin:10px 0 6px;color:var(--text);", "逐月收入" }
            SmoothAreaChartSvg {
                chart_id: "inc-grad".to_string(),
                points: inc_points,
                stroke_color: "#0D9488".to_string(),
                show_zero_line: false,
            }
            div { style: "font-size:12px;color:var(--text-muted);margin-top:8px;display:flex;align-items:center;gap:6px;",
                span { class: "legend-dot", style: "background:var(--income);flex-shrink:0;" }
                "收入 {format_cents(stats.income_total_cents)}，日均 {format_cents(stats.daily_avg_income_cents)}，共计{stats.income_count}笔"
            }
        }

        // 3. Comparison & Monthly Net Balance Card
        div { class: "card",
            h3 { style: "margin:0 0 12px;font-size:14px;font-weight:600;", "对比统计" }
            div { class: "compare-bar-row",
                span { style: "width:34px;color:var(--text-muted);", "支出" }
                div { class: "compare-bar-track",
                    div { class: "compare-bar-fill", style: "width:{exp_pct:.1}%;background:var(--expense);" }
                }
                strong { style: "min-width:74px;text-align:right;font-variant-numeric:tabular-nums;", "{format_cents(stats.expense_total_cents)}" }
            }
            div { class: "compare-bar-row",
                span { style: "width:34px;color:var(--text-muted);", "收入" }
                div { class: "compare-bar-track",
                    div { class: "compare-bar-fill", style: "width:{inc_pct:.1}%;background:var(--income);" }
                }
                strong { style: "min-width:74px;text-align:right;font-variant-numeric:tabular-nums;", "{format_cents(stats.income_total_cents)}" }
            }
            div { class: "compare-bar-row", style: "margin-bottom:14px;",
                span { style: "width:34px;color:var(--text-muted);", "结余" }
                div { class: "compare-bar-track",
                    div {
                        class: "compare-bar-fill",
                        style: if balance_cents >= 0 {
                            format!("width:{bal_pct:.1}%;background:var(--primary);")
                        } else {
                            format!("width:{bal_pct:.1}%;background:var(--transfer);")
                        },
                    }
                }
                strong { style: "min-width:74px;text-align:right;font-variant-numeric:tabular-nums;", "{format_cents(balance_cents)}" }
            }

            div { style: "font-size:13px;font-weight:600;margin:6px 0 6px;color:var(--text);", "月收支差" }
            SmoothAreaChartSvg {
                chart_id: "bal-grad".to_string(),
                points: diff_points,
                stroke_color: "#2563EB".to_string(),
                show_zero_line: true,
            }
            div { style: "font-size:12px;color:var(--text-muted);margin-top:8px;display:flex;align-items:flex-start;gap:6px;line-height:1.5;",
                span { class: "legend-dot", style: "background:var(--primary);flex-shrink:0;margin-top:5px;" }
                span {
                    "结余 {format_cents(balance_cents)}，日均 {format_cents(stats.daily_avg_balance_cents)}，{balance_tip}"
                }
            }
        }

        // 4. Member Expense/Income Comparison Card (shown when viewing "member" dimension)
        if dimension == "member" {
            {
                let mut map: std::collections::BTreeMap<String, (i64, i64)> = std::collections::BTreeMap::new();
                for s in &stats.expense_slices {
                    map.entry(s.label.clone()).or_insert((0, 0)).0 += s.amount_cents;
                }
                for s in &stats.income_slices {
                    map.entry(s.label.clone()).or_insert((0, 0)).1 += s.amount_cents;
                }
                let mut rows: Vec<(String, i64, i64)> = map
                    .into_iter()
                    .map(|(name, (exp, inc))| (name, exp, inc))
                    .collect();
                rows.sort_by(|a, b| (b.1 + b.2).cmp(&(a.1 + a.2)));
                let max_val = rows
                    .iter()
                    .flat_map(|(_, e, i)| [*e, *i])
                    .max()
                    .unwrap_or(1)
                    .max(1);

                rsx! {
                    div { class: "card",
                        h3 { style: "margin:0 0 12px;font-size:14px;font-weight:600;", "家庭成员消费对比" }
                        if rows.is_empty() {
                            div { style: "font-size:13px;color:var(--text-muted);", "本月暂无成员记账记录" }
                        } else {
                            div { style: "display:flex;flex-direction:column;gap:12px;",
                                for (member_name, exp_c, inc_c) in rows {
                                    {
                                        let e_pct = ((exp_c as f64 / max_val as f64) * 100.0).min(100.0);
                                        let i_pct = ((inc_c as f64 / max_val as f64) * 100.0).min(100.0);
                                        let net_c = inc_c - exp_c;
                                        rsx! {
                                            div { key: "mcomp-{member_name}", style: "padding:10px;border-radius:10px;background:var(--surface-muted);",
                                                div { style: "display:flex;justify-content:space-between;align-items:center;margin-bottom:6px;font-size:13px;",
                                                    strong { "{member_name}" }
                                                    span { style: "font-size:12px;color:var(--text-muted);font-variant-numeric:tabular-nums;",
                                                        "净结余 {format_cents(net_c)}"
                                                    }
                                                }
                                                div { class: "compare-bar-row", style: "margin-bottom:4px;",
                                                    span { style: "width:34px;font-size:12px;color:var(--text-muted);", "支出" }
                                                    div { class: "compare-bar-track",
                                                        div { class: "compare-bar-fill", style: "width:{e_pct:.1}%;background:var(--expense);" }
                                                    }
                                                    strong { style: "min-width:74px;text-align:right;font-size:12px;font-variant-numeric:tabular-nums;", "{format_cents(exp_c)}" }
                                                }
                                                div { class: "compare-bar-row", style: "margin-bottom:0;",
                                                    span { style: "width:34px;font-size:12px;color:var(--text-muted);", "收入" }
                                                    div { class: "compare-bar-track",
                                                        div { class: "compare-bar-fill", style: "width:{i_pct:.1}%;background:var(--income);" }
                                                    }
                                                    strong { style: "min-width:74px;text-align:right;font-size:12px;font-variant-numeric:tabular-nums;", "{format_cents(inc_c)}" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn DonutChartSvg(
    title: String,
    total_cents: i64,
    slices: Vec<StatsSliceDto>,
    empty_color: String,
) -> Element {
    let radius = 44.0_f64;
    let circumference = 2.0 * std::f64::consts::PI * radius;
    let total_sum: i64 = slices.iter().map(|s| s.amount_cents).sum();

    let mut segments: Vec<(String, String, String)> = Vec::new();
    if total_sum > 0 {
        let mut offset = 0.0_f64;
        for s in &slices {
            let frac = s.amount_cents as f64 / total_sum as f64;
            let seg_len = frac * circumference;
            let dasharray = format!("{:.2} {:.2}", seg_len, (circumference - seg_len).max(0.0));
            let dashoffset = format!("{:.2}", -offset);
            segments.push((s.color.clone(), dasharray, dashoffset));
            offset += seg_len;
        }
    }

    rsx! {
        svg {
            width: "120",
            height: "120",
            view_box: "0 0 120 120",
            style: "flex-shrink:0;",
            if segments.is_empty() {
                circle {
                    cx: "60",
                    cy: "60",
                    r: "44",
                    fill: "none",
                    stroke: "{empty_color}",
                    stroke_width: "14",
                    opacity: "0.35",
                }
            } else {
                g { transform: "rotate(-90 60 60)",
                    for (idx, (color, dasharray, dashoffset)) in segments.into_iter().enumerate() {
                        circle {
                            key: "{idx}",
                            cx: "60",
                            cy: "60",
                            r: "44",
                            fill: "none",
                            stroke: "{color}",
                            stroke_width: "14",
                            stroke_dasharray: "{dasharray}",
                            stroke_dashoffset: "{dashoffset}",
                        }
                    }
                }
            }
            text {
                x: "60",
                y: "54",
                text_anchor: "middle",
                font_size: "11",
                fill: "var(--text-muted)",
                "{title}"
            }
            text {
                x: "60",
                y: "72",
                text_anchor: "middle",
                font_size: "13",
                font_weight: "700",
                fill: "var(--text)",
                "{format_cents(total_cents)}"
            }
        }
    }
}

/// Build a smooth cubic Bézier SVG path (Catmull-Rom with clamped tangents) through `coords`.
fn build_smooth_path(coords: &[(f64, f64)], min_y: f64, max_y: f64) -> String {
    if coords.is_empty() {
        return String::new();
    }
    let mut d = format!("M {:.1} {:.1}", coords[0].0, coords[0].1);
    if coords.len() == 1 {
        return d;
    }
    for i in 0..coords.len() - 1 {
        let p0 = if i == 0 { coords[0] } else { coords[i - 1] };
        let p1 = coords[i];
        let p2 = coords[i + 1];
        let p3 = if i + 2 < coords.len() {
            coords[i + 2]
        } else {
            coords[i + 1]
        };

        let cp1x = p1.0 + (p2.0 - p0.0) / 6.0;
        let cp1y = (p1.1 + (p2.1 - p0.1) / 6.0).clamp(min_y, max_y);
        let cp2x = p2.0 - (p3.0 - p1.0) / 6.0;
        let cp2y = (p2.1 - (p3.1 - p1.1) / 6.0).clamp(min_y, max_y);

        d.push_str(&format!(
            " C {:.1} {:.1}, {:.1} {:.1}, {:.1} {:.1}",
            cp1x, cp1y, cp2x, cp2y, p2.0, p2.1
        ));
    }
    d
}

#[component]
fn SmoothAreaChartSvg(
    chart_id: String,
    points: Vec<(String, i64)>,
    stroke_color: String,
    show_zero_line: bool,
) -> Element {
    let w = 320.0_f64;
    let h = 114.0_f64;
    let pad_x = 16.0_f64;
    let pad_top = 12.0_f64;
    let pad_bottom = 24.0_f64;
    let chart_h = h - pad_top - pad_bottom;
    let bottom_y = pad_top + chart_h;

    let (min_val, max_val) = if show_zero_line {
        let mn = points.iter().map(|(_, v)| *v).min().unwrap_or(0).min(0) as f64;
        let mx = points.iter().map(|(_, v)| *v).max().unwrap_or(0).max(0) as f64;
        if (mx - mn).abs() < 1.0 {
            (-100.0, 100.0)
        } else {
            (mn, mx)
        }
    } else {
        let mx = points.iter().map(|(_, v)| *v).max().unwrap_or(0).max(1) as f64;
        (0.0, mx)
    };
    let span = (max_val - min_val).max(1.0);

    let count = points.len().max(2);
    let step_x = (w - 2.0 * pad_x) / (count - 1) as f64;

    let coords: Vec<(f64, f64)> = points
        .iter()
        .enumerate()
        .map(|(i, (_, v))| {
            let x = pad_x + i as f64 * step_x;
            let norm = (*v as f64 - min_val) / span;
            let y = bottom_y - norm * chart_h;
            (x, y)
        })
        .collect();

    let zero_y = bottom_y - ((0.0 - min_val) / span) * chart_h;
    let line_d = build_smooth_path(&coords, pad_top, bottom_y);
    let area_d = if !line_d.is_empty()
        && let (Some(&(first_x, _)), Some(&(last_x, _))) = (coords.first(), coords.last())
    {
        let base_y = if show_zero_line { zero_y } else { bottom_y };
        format!(
            "{line_d} L {:.1} {:.1} L {:.1} {:.1} Z",
            last_x, base_y, first_x, base_y
        )
    } else {
        String::new()
    };

    let grad_ref = format!("url(#{chart_id})");

    rsx! {
        svg {
            width: "100%",
            height: "114",
            view_box: "0 0 320 114",
            defs {
                linearGradient {
                    id: "{chart_id}",
                    x1: "0",
                    y1: "0",
                    x2: "0",
                    y2: "1",
                    stop { offset: "0%", stop_color: "{stroke_color}", stop_opacity: "0.42" }
                    stop { offset: "100%", stop_color: "{stroke_color}", stop_opacity: "0.02" }
                }
            }
            if show_zero_line {
                line {
                    x1: "{pad_x:.1}",
                    y1: "{zero_y:.1}",
                    x2: "{w - pad_x:.1}",
                    y2: "{zero_y:.1}",
                    stroke: "var(--text-muted)",
                    stroke_width: "1",
                    stroke_dasharray: "3 3",
                    opacity: "0.55",
                }
                text {
                    x: "{pad_x + 2.0:.1}",
                    y: "{(zero_y - 3.0).max(10.0):.1}",
                    font_size: "9",
                    fill: "var(--text-muted)",
                    "0"
                }
            }
            if !area_d.is_empty() {
                path { d: "{area_d}", fill: "{grad_ref}" }
                path {
                    d: "{line_d}",
                    fill: "none",
                    stroke: "{stroke_color}",
                    stroke_width: "2.2",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                }
            }
            for (i, (label, _)) in points.iter().enumerate() {
                if let Some(&(x, _)) = coords.get(i) {
                    text {
                        key: "lbl-{i}",
                        x: "{x:.1}",
                        y: "107",
                        text_anchor: "middle",
                        font_size: "10",
                        fill: "var(--text-muted)",
                        "{label}"
                    }
                }
            }
        }
    }
}
