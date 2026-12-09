use dioxus::prelude::*;

use crate::models::{format_cents, MonthlyTrendPointDto, StatsOverviewDto, StatsSliceDto};
use crate::ui::icons::Icon;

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
    let max_compare = stats
        .expense_total_cents
        .max(stats.income_total_cents)
        .max(1);
    let exp_pct = ((stats.expense_total_cents as f64 / max_compare as f64) * 100.0).min(100.0);
    let inc_pct = ((stats.income_total_cents as f64 / max_compare as f64) * 100.0).min(100.0);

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

        div { class: "card",
            div { class: "dim-tabs",
                for (code, label) in [
                    ("category", "分类"),
                    ("tag", "标签"),
                    ("merchant", "商家"),
                    ("account", "账户"),
                    ("member", "成员"),
                ] {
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
                            div { class: "legend-item", key: "{slice.label}",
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

            div { style: "font-size:13px;font-weight:600;margin:8px 0 6px;", "逐月支出" }
            TrendAreaSvg { points: stats.trend.clone(), is_income: false }
            div { style: "font-size:12px;color:var(--text-muted);margin-top:8px;display:flex;align-items:center;gap:6px;",
                span { class: "legend-dot", style: "background:var(--expense);" }
                "支出 {format_cents(stats.expense_total_cents)}，日均 {format_cents(stats.daily_avg_expense_cents)}，共计 {stats.expense_count} 笔"
            }
        }

        div { class: "card",
            div { class: "donut-row",
                DonutChartSvg {
                    title: "总收入".to_string(),
                    total_cents: stats.income_total_cents,
                    slices: stats.income_slices.clone(),
                    empty_color: "#10B981".to_string(),
                }
                div { class: "donut-legend",
                    if stats.income_slices.is_empty() {
                        div { style: "font-size:13px;color:var(--text-muted);", "暂无收入数据" }
                    } else {
                        for slice in &stats.income_slices {
                            div { class: "legend-item", key: "{slice.label}",
                                div { class: "legend-left",
                                    span { class: "legend-dot", style: "background:{slice.color};" }
                                    span { "{slice.label}" }
                                }
                                strong { "{format_cents(slice.amount_cents)}" }
                            }
                        }
                    }
                }
            }

            div { style: "font-size:13px;font-weight:600;margin:8px 0 6px;", "逐月收入" }
            TrendAreaSvg { points: stats.trend.clone(), is_income: true }
        }

        div { class: "card",
            h3 { style: "margin:0 0 12px;font-size:14px;", "对比统计" }
            div { class: "compare-bar-row",
                span { style: "width:34px;color:var(--text-muted);", "支出" }
                div { class: "compare-bar-track",
                    div { class: "compare-bar-fill", style: "width:{exp_pct:.1}%;background:var(--expense);" }
                }
                strong { style: "min-width:74px;text-align:right;", "{format_cents(stats.expense_total_cents)}" }
            }
            div { class: "compare-bar-row", style: "margin-bottom:0;",
                span { style: "width:34px;color:var(--text-muted);", "收入" }
                div { class: "compare-bar-track",
                    div { class: "compare-bar-fill", style: "width:{inc_pct:.1}%;background:var(--income);" }
                }
                strong { style: "min-width:74px;text-align:right;", "{format_cents(stats.income_total_cents)}" }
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

#[component]
fn TrendAreaSvg(points: Vec<MonthlyTrendPointDto>, is_income: bool) -> Element {
    let w = 320.0_f64;
    let h = 110.0_f64;
    let pad_x = 18.0_f64;
    let pad_top = 12.0_f64;
    let pad_bottom = 24.0_f64;
    let chart_h = h - pad_top - pad_bottom;

    let values: Vec<i64> = points
        .iter()
        .map(|p| if is_income { p.income_cents } else { p.expense_cents })
        .collect();
    let max_val = values.iter().copied().max().unwrap_or(0).max(1) as f64;
    let count = points.len().max(2);
    let step_x = (w - 2.0 * pad_x) / (count - 1) as f64;

    let coords: Vec<(f64, f64)> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let x = pad_x + i as f64 * step_x;
            let y = pad_top + chart_h - ((*v as f64 / max_val) * chart_h);
            (x, y)
        })
        .collect();

    let mut line_d = String::new();
    let mut area_d = String::new();
    if let Some(&(first_x, first_y)) = coords.first() {
        line_d.push_str(&format!("M {:.1} {:.1}", first_x, first_y));
        area_d.push_str(&format!(
            "M {:.1} {:.1} L {:.1} {:.1}",
            first_x,
            pad_top + chart_h,
            first_x,
            first_y
        ));
        for &(x, y) in coords.iter().skip(1) {
            line_d.push_str(&format!(" L {:.1} {:.1}", x, y));
            area_d.push_str(&format!(" L {:.1} {:.1}", x, y));
        }
        if let Some(&(last_x, _)) = coords.last() {
            area_d.push_str(&format!(" L {:.1} {:.1} Z", last_x, pad_top + chart_h));
        }
    }

    let stroke_color = if is_income { "#10B981" } else { "#E11D48" };
    let fill_color = if is_income {
        "rgba(16, 185, 129, 0.18)"
    } else {
        "rgba(225, 29, 72, 0.16)"
    };

    rsx! {
        svg {
            width: "100%",
            height: "110",
            view_box: "0 0 320 110",
            if !area_d.is_empty() {
                path { d: "{area_d}", fill: "{fill_color}" }
                path {
                    d: "{line_d}",
                    fill: "none",
                    stroke: "{stroke_color}",
                    stroke_width: "2.2",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                }
            }
            for (i, p) in points.iter().enumerate() {
                if let Some(&(x, y)) = coords.get(i) {
                    g { key: "pt-{i}",
                        circle { cx: "{x:.1}", cy: "{y:.1}", r: "3", fill: "{stroke_color}" }
                        text {
                            x: "{x:.1}",
                            y: "104",
                            text_anchor: "middle",
                            font_size: "10",
                            fill: "var(--text-muted)",
                            "{p.label}"
                        }
                    }
                }
            }
        }
    }
}
