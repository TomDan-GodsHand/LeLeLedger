use dioxus::prelude::*;

pub const CATEGORY_ICON_OPTIONS: &[(&str, &str)] = &[
    ("utensils", "餐饮"),
    ("coffee", "饮品"),
    ("car", "交通"),
    ("shopping-bag", "购物"),
    ("package", "日用"),
    ("home", "居住"),
    ("smartphone", "话费"),
    ("gamepad", "娱乐"),
    ("heart-pulse", "医疗"),
    ("piggy-bank", "攒钱"),
    ("plane", "旅游"),
    ("briefcase", "工资"),
    ("gift", "红包"),
    ("trending-up", "理财"),
    ("bookmark", "其他"),
];

/// Map legacy emoji icons or unknown keys cleanly to a Lucide icon key.
pub fn normalize_icon_key(raw: &str) -> &'static str {
    match raw.trim() {
        "utensils" | "🍜" => "utensils",
        "coffee" | "☕" => "coffee",
        "car" | "🚇" | "🚗" => "car",
        "shopping-bag" | "🛍️" | "🛍" => "shopping-bag",
        "package" | "🧻" => "package",
        "home" | "🏠" => "home",
        "smartphone" | "📱" => "smartphone",
        "gamepad" | "🎮" => "gamepad",
        "heart-pulse" | "💊" => "heart-pulse",
        "piggy-bank" | "🐷" => "piggy-bank",
        "plane" | "✈️" => "plane",
        "briefcase" | "💼" => "briefcase",
        "gift" | "🎁" => "gift",
        "trending-up" | "📈" => "trending-up",
        "credit-card" | "💳" => "credit-card",
        "landmark" | "🏦" => "landmark",
        "banknote" | "💵" => "banknote",
        "wallet" => "wallet",
        "arrow-left-right" | "🔄" => "arrow-left-right",
        "rotate-ccw" | "↩️" => "rotate-ccw",
        "tag" | "🏷️" => "tag",
        _ => "bookmark",
    }
}

pub fn account_type_icon_key(acc_type: &str) -> &'static str {
    match acc_type {
        "credit_card" => "credit-card",
        "debit_card" => "landmark",
        "cash" => "banknote",
        "alipay" | "wechat" => "smartphone",
        _ => "wallet",
    }
}

#[component]
pub fn Icon(
    name: &'static str,
    #[props(default = 20)] size: u32,
    #[props(default = "currentColor".to_string())] color: String,
) -> Element {
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "{color}",
            stroke_width: "1.85",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            style: "display:block;flex-shrink:0;",
            match name {
                "menu" => rsx! {
                    line { x1: "4", y1: "6", x2: "20", y2: "6" }
                    line { x1: "4", y1: "12", x2: "20", y2: "12" }
                    line { x1: "4", y1: "18", x2: "20", y2: "18" }
                },
                "arrow-left" => rsx! {
                    line { x1: "19", y1: "12", x2: "5", y2: "12" }
                    polyline { points: "12 19 5 12 12 5" }
                },
                "plus" => rsx! {
                    line { x1: "12", y1: "5", x2: "12", y2: "19" }
                    line { x1: "5", y1: "12", x2: "19", y2: "12" }
                },
                "x" => rsx! {
                    line { x1: "18", y1: "6", x2: "6", y2: "18" }
                    line { x1: "6", y1: "6", x2: "18", y2: "18" }
                },
                "check" => rsx! {
                    polyline { points: "20 6 9 17 4 12" }
                },
                "chevron-left" => rsx! {
                    polyline { points: "15 18 9 12 15 6" }
                },
                "chevron-right" => rsx! {
                    polyline { points: "9 18 15 12 9 6" }
                },
                "chevron-down" => rsx! {
                    polyline { points: "6 9 12 15 18 9" }
                },
                "home" => rsx! {
                    path { d: "M3 9l9-7 9 7v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" }
                    polyline { points: "9 22 9 12 15 12 15 22" }
                },
                "wallet" => rsx! {
                    path { d: "M21 12V7H5a2 2 0 0 1 0-4h14v4" }
                    path { d: "M3 5v14a2 2 0 0 0 2 2h16v-5" }
                    path { d: "M18 12a2 2 0 0 0 0 4h4v-4z" }
                },
                "pie-chart" => rsx! {
                    path { d: "M21.21 15.89A10 10 0 1 1 8 2.83" }
                    path { d: "M22 12A10 10 0 0 0 12 2v10z" }
                },
                "eye" => rsx! {
                    path { d: "M2 12s3-7 10-7 10 7 10 7-3 7-10 7-10-7-10-7Z" }
                    circle { cx: "12", cy: "12", r: "3" }
                },
                "eye-off" => rsx! {
                    path { d: "M9.88 9.88a3 3 0 1 0 4.24 4.24" }
                    path { d: "M10.73 5.08A10.43 10.43 0 0 1 12 5c7 0 10 7 10 7a13.16 13.16 0 0 1-1.67 2.68" }
                    path { d: "M6.61 6.61A13.526 13.526 0 0 0 2 12s3 7 10 7a9.74 9.74 0 0 0 5.39-1.61" }
                    line { x1: "2", y1: "2", x2: "22", y2: "22" }
                },
                "edit" => rsx! {
                    path { d: "M17 3a2.85 2.83 0 1 1 4 4L7.5 20.5 2 22l1.5-5.5Z" }
                },
                "trash" => rsx! {
                    polyline { points: "3 6 5 6 21 6" }
                    path { d: "M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2" }
                },
                "copy" => rsx! {
                    rect { x: "9", y: "9", width: "13", height: "13", rx: "2", ry: "2" }
                    path { d: "M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" }
                },
                "backspace" => rsx! {
                    path { d: "M21 4H8l-7 8 7 8h13a2 2 0 0 0 2-2V6a2 2 0 0 0-2-2z" }
                    line { x1: "18", y1: "9", x2: "12", y2: "15" }
                    line { x1: "12", y1: "9", x2: "18", y2: "15" }
                },
                "calendar" => rsx! {
                    rect { x: "3", y: "4", width: "18", height: "18", rx: "2", ry: "2" }
                    line { x1: "16", y1: "2", x2: "16", y2: "6" }
                    line { x1: "8", y1: "2", x2: "8", y2: "6" }
                    line { x1: "3", y1: "10", x2: "21", y2: "10" }
                },
                "clock" => rsx! {
                    circle { cx: "12", cy: "12", r: "10" }
                    polyline { points: "12 6 12 12 16 14" }
                },
                "tag" => rsx! {
                    path { d: "M20.59 13.41l-7.17 7.17a2 2 0 0 1-2.83 0L2 12V2h10l8.59 8.59a2 2 0 0 1 0 2.82z" }
                    line { x1: "7", y1: "7", x2: "7.01", y2: "7" }
                },
                "store" => rsx! {
                    path { d: "m2 7 4.41-4.41A2 2 0 0 1 7.83 2h8.34a2 2 0 0 1 1.42.59L22 7" }
                    path { d: "M4 12v8a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-8" }
                    path { d: "M2 7h20v3a2 2 0 0 1-4 0 2 2 0 0 1-4 0 2 2 0 0 1-4 0 2 2 0 0 1-4 0 2 2 0 0 1-4 0V7z" }
                },
                "rotate-ccw" => rsx! {
                    path { d: "M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8" }
                    path { d: "M3 3v5h5" }
                },
                "arrow-left-right" => rsx! {
                    path { d: "M8 3 4 7l4 4" }
                    path { d: "M4 7h16" }
                    path { d: "m16 21 4-4-4-4" }
                    path { d: "M20 17H4" }
                },
                "bot" => rsx! {
                    rect { x: "3", y: "11", width: "18", height: "10", rx: "2" }
                    circle { cx: "12", cy: "5", r: "2" }
                    path { d: "M12 7v4" }
                    line { x1: "8", y1: "16", x2: "8", y2: "16" }
                    line { x1: "16", y1: "16", x2: "16", y2: "16" }
                },
                "settings" => rsx! {
                    circle { cx: "12", cy: "12", r: "3" }
                    path { d: "M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" }
                },
                "sun" => rsx! {
                    circle { cx: "12", cy: "12", r: "4" }
                    path { d: "M12 2v2" }
                    path { d: "M12 20v2" }
                    path { d: "m4.93 4.93 1.41 1.41" }
                    path { d: "m17.66 17.66 1.41 1.41" }
                    path { d: "M2 12h2" }
                    path { d: "M20 12h2" }
                    path { d: "m6.34 17.66-1.41 1.41" }
                    path { d: "m19.07 4.93-1.41 1.41" }
                },
                "moon" => rsx! {
                    path { d: "M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z" }
                },
                "monitor" => rsx! {
                    rect { x: "2", y: "3", width: "20", height: "14", rx: "2" }
                    line { x1: "8", y1: "21", x2: "16", y2: "21" }
                    line { x1: "12", y1: "17", x2: "12", y2: "21" }
                },
                "log-out" => rsx! {
                    path { d: "M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4" }
                    polyline { points: "16 17 21 12 16 7" }
                    line { x1: "21", y1: "12", x2: "9", y2: "12" }
                },
                "credit-card" => rsx! {
                    rect { x: "2", y: "5", width: "20", height: "14", rx: "2" }
                    line { x1: "2", y1: "10", x2: "22", y2: "10" }
                },
                "landmark" => rsx! {
                    line { x1: "3", y1: "22", x2: "21", y2: "22" }
                    line { x1: "6", y1: "18", x2: "6", y2: "11" }
                    line { x1: "10", y1: "18", x2: "10", y2: "11" }
                    line { x1: "14", y1: "18", x2: "14", y2: "11" }
                    line { x1: "18", y1: "18", x2: "18", y2: "11" }
                    polygon { points: "12 2 20 7 4 7" }
                },
                "banknote" => rsx! {
                    rect { x: "2", y: "6", width: "20", height: "12", rx: "2" }
                    circle { cx: "12", cy: "12", r: "2" }
                    path { d: "M6 12h.01M18 12h.01" }
                },
                "smartphone" => rsx! {
                    rect { x: "5", y: "2", width: "14", height: "20", rx: "2", ry: "2" }
                    line { x1: "12", y1: "18", x2: "12.01", y2: "18" }
                },
                "utensils" => rsx! {
                    path { d: "M3 2v7c0 1.1.9 2 2 2h4a2 2 0 0 0 2-2V2" }
                    path { d: "M7 2v20" }
                    path { d: "M21 15V2v0a5 5 0 0 0-5 5v6c0 1.1.9 2 2 2h3Zm0 0v7" }
                },
                "coffee" => rsx! {
                    path { d: "M17 8h1a4 4 0 1 1 0 8h-1" }
                    path { d: "M3 8h14v9a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4Z" }
                    line { x1: "6", y1: "2", x2: "6", y2: "4" }
                    line { x1: "10", y1: "2", x2: "10", y2: "4" }
                    line { x1: "14", y1: "2", x2: "14", y2: "4" }
                },
                "car" => rsx! {
                    path { d: "M19 17h2c.6 0 1-.4 1-1v-3c0-.9-.7-1.7-1.5-1.9C18.7 10.6 16 10 16 10s-1.3-1.4-2.2-2.3c-.5-.4-1.1-.7-1.8-.7H5c-.6 0-1.1.4-1.4.9l-1.4 2.9A3.7 3.7 0 0 0 2 12v4c0 .6.4 1 1 1h2" }
                    circle { cx: "7", cy: "17", r: "2" }
                    path { d: "M9 17h6" }
                    circle { cx: "17", cy: "17", r: "2" }
                },
                "shopping-bag" => rsx! {
                    path { d: "M6 2 3 6v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2V6l-3-4Z" }
                    line { x1: "3", y1: "6", x2: "21", y2: "6" }
                    path { d: "M16 10a4 4 0 0 1-8 0" }
                },
                "package" => rsx! {
                    path { d: "m16.5 9.4-9-5.19" }
                    path { d: "M21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16z" }
                    polyline { points: "3.27 6.96 12 12.01 20.73 6.96" }
                    line { x1: "12", y1: "22.08", x2: "12", y2: "12" }
                },
                "gamepad" => rsx! {
                    line { x1: "6", y1: "12", x2: "10", y2: "12" }
                    line { x1: "8", y1: "10", x2: "8", y2: "14" }
                    line { x1: "15", y1: "13", x2: "15.01", y2: "13" }
                    line { x1: "18", y1: "11", x2: "18.01", y2: "11" }
                    rect { x: "2", y: "6", width: "20", height: "12", rx: "2" }
                },
                "heart-pulse" => rsx! {
                    path { d: "M19 14c1.49-1.46 3-3.21 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.76 0-3 .5-4.5 2-1.5-1.5-2.74-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4.05 3 5.5l7 7Z" }
                    path { d: "M3.22 12H9.5l.5-1 2 4.5 2-7 1.5 3.5h5.27" }
                },
                "piggy-bank" => rsx! {
                    path { d: "M19 5c-1.5 0-2.8 1.4-3 2-3.5-1.5-11-.3-11 5 0 1.8 0 3 2 4.5V20h4v-2h3v2h4v-4c1-.5 1.7-1 2-2h2v-4h-2c0-1-.5-1.5-1-2V5z" }
                    path { d: "M2 9v1c0 1.1.9 2 2 2h1" }
                    path { d: "M16 11h.01" }
                },
                "plane" => rsx! {
                    path { d: "M17.8 19.2 16 11l3.5-3.5C21 6 21.5 4 21 3c-1-.5-3 0-4.5 1.5L13 8 4.8 6.2c-.5-.1-.9.1-1.1.5l-.3.5c-.2.5-.1 1 .3 1.3L9 12l-2 3H4l-1 1 3 2 2 3 1-1v-3l3-2 3.5 5.3c.3.4.8.5 1.3.3l.5-.2c.4-.3.6-.7.5-1.2z" }
                },
                "briefcase" => rsx! {
                    rect { x: "2", y: "7", width: "20", height: "14", rx: "2", ry: "2" }
                    path { d: "M16 21V5a2 2 0 0 0-2-2h-4a2 2 0 0 0-2 2v16" }
                },
                "gift" => rsx! {
                    rect { x: "3", y: "8", width: "18", height: "4", rx: "1" }
                    path { d: "M12 8v13" }
                    path { d: "M19 12v7a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2v-7" }
                    path { d: "M7.5 8a2.5 2.5 0 0 1 0-5A4.8 8 0 0 1 12 8a4.8 8 0 0 1 4.5-5 2.5 2.5 0 0 1 0 5" }
                },
                "trending-up" => rsx! {
                    polyline { points: "22 7 13.5 15.5 8.5 10.5 2 17" }
                    polyline { points: "16 7 22 7 22 13" }
                },
                "sliders" => rsx! {
                    line { x1: "4", y1: "21", x2: "4", y2: "14" }
                    line { x1: "4", y1: "10", x2: "4", y2: "3" }
                    line { x1: "12", y1: "21", x2: "12", y2: "12" }
                    line { x1: "12", y1: "8", x2: "12", y2: "3" }
                    line { x1: "20", y1: "21", x2: "20", y2: "16" }
                    line { x1: "20", y1: "12", x2: "20", y2: "3" }
                    line { x1: "2", y1: "14", x2: "6", y2: "14" }
                    line { x1: "10", y1: "8", x2: "14", y2: "8" }
                    line { x1: "18", y1: "16", x2: "22", y2: "16" }
                },
                "users" => rsx! {
                    path { d: "M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2" }
                    circle { cx: "9", cy: "7", r: "4" }
                    path { d: "M22 21v-2a4 4 0 0 0-3-3.87" }
                    path { d: "M16 3.13a4 4 0 0 1 0 7.75" }
                },
                "book" => rsx! {
                    path { d: "M4 19.5v-15A2.5 2.5 0 0 1 6.5 2H20v20H6.5a2.5 2.5 0 0 1 0-5H20" }
                },
                "download" => rsx! {
                    path { d: "M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" }
                    polyline { points: "7 10 12 15 17 10" }
                    line { x1: "12", y1: "15", x2: "12", y2: "3" }
                },
                "bell" => rsx! {
                    path { d: "M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9" }
                    path { d: "M10.3 21a1.94 1.94 0 0 0 3.4 0" }
                },
                "percent" => rsx! {
                    line { x1: "19", y1: "5", x2: "5", y2: "19" }
                    circle { cx: "6.5", cy: "6.5", r: "2.5" }
                    circle { cx: "17.5", cy: "17.5", r: "2.5" }
                },
                _ => rsx! {
                    path { d: "m19 21-7-4-7 4V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2v16z" }
                },
            }
        }
    }
}
