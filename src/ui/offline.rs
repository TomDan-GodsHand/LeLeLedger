use dioxus::prelude::*;
use serde::{Deserialize, Serialize};

use crate::api;
use crate::models::{
    format_cents, tx_type_label, AccountDto, CategoryDto, LedgerSyncSnapshotDto,
    MonthlySummaryDto, SaveTransactionInput, TagDto, TransactionDto, UserInfo,
};
use crate::ui::icons::Icon;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OutboxOp {
    pub op_id: String,
    /// "upsert" or "delete"
    pub op_type: String,
    pub ledger_id: i64,
    #[serde(default)]
    pub client_uuid: Option<String>,
    #[serde(default)]
    pub tx_id: Option<i64>,
    #[serde(default)]
    pub expected_version: Option<i64>,
    #[serde(default)]
    pub payload: Option<SaveTransactionInput>,
    #[serde(default)]
    pub created_at_ms: i64,
    /// "pending" or "conflict"
    #[serde(default = "default_pending_status")]
    pub status: String,
    #[serde(default)]
    pub conflict_message: Option<String>,
    #[serde(default)]
    pub conflict_server_tx: Option<TransactionDto>,
}

fn default_pending_status() -> String {
    "pending".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct OfflineStatsDto {
    #[serde(default)]
    pub tx_count: i64,
    #[serde(default)]
    pub pending_count: i64,
    #[serde(default)]
    pub conflict_count: i64,
    #[serde(default)]
    pub synced_at_utc: String,
    #[serde(default)]
    pub approx_kb: i64,
}

fn json_str_literal(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string())
}

pub async fn gen_client_uuid() -> String {
    if let Ok(val) = document::eval(
        "return (window.__leleOffline && window.__leleOffline.genUuid) ? window.__leleOffline.genUuid() : (Date.now().toString(36) + '-' + Math.random().toString(36).slice(2));",
    )
    .await
        && let Some(s) = val.as_str()
        && !s.is_empty()
    {
        return s.to_string();
    }
    "offline-op-fallback".to_string()
}

pub async fn now_ms() -> i64 {
    document::eval("return Date.now();")
        .await
        .ok()
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
}

pub async fn is_navigator_online() -> bool {
    document::eval("return typeof navigator === 'undefined' ? true : (navigator.onLine !== false);")
        .await
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(true)
}

pub async fn get_cached_user() -> Option<UserInfo> {
    let val = document::eval(
        "return (window.__leleOffline) ? await window.__leleOffline.getMeta('last_user') : null;",
    )
    .await
    .ok()?;
    if val.is_null() {
        return None;
    }
    serde_json::from_value::<UserInfo>(val).ok()
}

pub async fn save_cached_user(user: &UserInfo) {
    if let Ok(js_json) = serde_json::to_string(user) {
        let code = format!(
            "if (window.__leleOffline) {{ await window.__leleOffline.setMeta('last_user', {js_json}); }} return true;"
        );
        let _ = document::eval(&code).await;
    }
}

pub async fn clear_cached_user() {
    let _ = document::eval(
        "if (window.__leleOffline) { await window.__leleOffline.setMeta('last_user', null); } return true;",
    )
    .await;
}

pub async fn get_snapshot(ledger_id: i64) -> Option<LedgerSyncSnapshotDto> {
    let code = format!(
        "return (window.__leleOffline) ? await window.__leleOffline.getSnapshot({ledger_id}) : null;"
    );
    let val = document::eval(&code).await.ok()?;
    if val.is_null() {
        return None;
    }
    serde_json::from_value::<LedgerSyncSnapshotDto>(val).ok()
}

pub async fn save_snapshot(snapshot: &LedgerSyncSnapshotDto) {
    if let Ok(js_json) = serde_json::to_string(snapshot) {
        let code = format!(
            "if (window.__leleOffline) {{ await window.__leleOffline.saveSnapshot({js_json}); }} return true;"
        );
        let _ = document::eval(&code).await;
    }
}

pub async fn list_outbox(ledger_id: Option<i64>) -> Vec<OutboxOp> {
    let arg = ledger_id
        .map(|id| id.to_string())
        .unwrap_or_else(|| "null".to_string());
    let code = format!(
        "return (window.__leleOffline) ? await window.__leleOffline.listOutbox({arg}) : [];"
    );
    let Ok(val) = document::eval(&code).await else {
        return Vec::new();
    };
    serde_json::from_value::<Vec<OutboxOp>>(val).unwrap_or_default()
}

pub async fn put_outbox(op: &OutboxOp) -> bool {
    let Ok(js_json) = serde_json::to_string(op) else {
        return false;
    };
    let code = format!(
        "return (window.__leleOffline) ? await window.__leleOffline.putOutbox({js_json}) : false;"
    );
    document::eval(&code)
        .await
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

pub async fn remove_outbox(op_id: &str) -> bool {
    let lit = json_str_literal(op_id);
    let code = format!(
        "return (window.__leleOffline) ? await window.__leleOffline.removeOutbox({lit}) : false;"
    );
    document::eval(&code)
        .await
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

pub async fn get_offline_stats(ledger_id: i64) -> OfflineStatsDto {
    let code = format!(
        "return (window.__leleOffline) ? await window.__leleOffline.getStats({ledger_id}) : null;"
    );
    document::eval(&code)
        .await
        .ok()
        .and_then(|v| serde_json::from_value::<OfflineStatsDto>(v).ok())
        .unwrap_or_default()
}

pub async fn export_snapshot_download(ledger_id: i64) -> bool {
    let code = format!(
        "return (window.__leleOffline) ? await window.__leleOffline.exportSnapshotDownload({ledger_id}) : false;"
    );
    document::eval(&code)
        .await
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

pub async fn pick_snapshot_from_file() -> Option<LedgerSyncSnapshotDto> {
    let val = document::eval(
        "return (window.__leleOffline) ? await window.__leleOffline.pickJsonFileText() : '';",
    )
    .await
    .ok()?;
    let txt = val.as_str()?;
    if txt.trim().is_empty() {
        return None;
    }
    serde_json::from_str::<LedgerSyncSnapshotDto>(txt).ok()
}

pub async fn enqueue_upsert(mut input: SaveTransactionInput) -> Result<OutboxOp, String> {
    let cu = match input.client_uuid.clone().filter(|s| !s.trim().is_empty()) {
        Some(v) => v,
        None => {
            let generated = gen_client_uuid().await;
            input.client_uuid = Some(generated.clone());
            generated
        }
    };
    let ts = now_ms().await;
    // Reuse op_id if updating an already-queued offline operation for the same tx/uuid
    let existing = list_outbox(Some(input.ledger_id)).await;
    let op_id = existing
        .iter()
        .find(|o| {
            o.op_type == "upsert"
                && ((input.id.is_some() && o.tx_id == input.id)
                    || o.client_uuid.as_deref() == Some(cu.as_str()))
        })
        .map(|o| o.op_id.clone())
        .unwrap_or_else(|| format!("op-{ts}-{cu}"));

    let local_tx_id = input.id.or(Some(-(ts % 1_000_000_000).max(1)));
    let op = OutboxOp {
        op_id,
        op_type: "upsert".to_string(),
        ledger_id: input.ledger_id,
        client_uuid: Some(cu),
        tx_id: local_tx_id,
        expected_version: input.expected_version,
        payload: Some(input),
        created_at_ms: ts,
        status: "pending".to_string(),
        conflict_message: None,
        conflict_server_tx: None,
    };
    if put_outbox(&op).await {
        Ok(op)
    } else {
        Err("写入本机离线队列失败".to_string())
    }
}

pub async fn enqueue_delete(
    ledger_id: i64,
    tx_id: i64,
    client_uuid: Option<String>,
    expected_version: Option<i64>,
) -> Result<(), String> {
    // If deleting a local-only offline transaction (negative temp id), simply remove its pending upsert
    let existing = list_outbox(Some(ledger_id)).await;
    for o in &existing {
        let same_tx = o.tx_id == Some(tx_id)
            || (client_uuid.is_some() && o.client_uuid == client_uuid);
        if same_tx && o.op_type == "upsert" {
            let _ = remove_outbox(&o.op_id).await;
            if tx_id <= 0 {
                return Ok(());
            }
        }
    }
    if tx_id <= 0 {
        return Ok(());
    }
    let ts = now_ms().await;
    let op = OutboxOp {
        op_id: format!("del-{ts}-{tx_id}"),
        op_type: "delete".to_string(),
        ledger_id,
        client_uuid,
        tx_id: Some(tx_id),
        expected_version,
        payload: None,
        created_at_ms: ts,
        status: "pending".to_string(),
        conflict_message: None,
        conflict_server_tx: None,
    };
    if put_outbox(&op).await {
        Ok(())
    } else {
        Err("写入本机离线删除队列失败".to_string())
    }
}

/// Replay all pending (non-conflict) outbox operations for a ledger against the server.
/// Returns `(synced_count, new_conflict_count, network_failed)`.
pub async fn sync_outbox_for_ledger(ledger_id: i64) -> (usize, usize, bool) {
    let ops = list_outbox(Some(ledger_id)).await;
    let mut synced = 0usize;
    let mut conflicts = 0usize;
    let mut network_failed = false;

    for mut op in ops {
        if op.status == "conflict" {
            continue;
        }
        if op.op_type == "upsert" {
            let Some(mut input) = op.payload.clone() else {
                let _ = remove_outbox(&op.op_id).await;
                continue;
            };
            // Negative tx_id was a local temp id for an offline-created transaction
            if input.id.is_some_and(|id| id <= 0) {
                input.id = None;
            }
            match api::save_transaction_with_conflict(input).await {
                Ok(outcome) => {
                    if outcome.conflict {
                        op.status = "conflict".to_string();
                        op.conflict_message = outcome.conflict_message;
                        op.conflict_server_tx = outcome.server_tx;
                        let _ = put_outbox(&op).await;
                        conflicts += 1;
                    } else {
                        let _ = remove_outbox(&op.op_id).await;
                        synced += 1;
                    }
                }
                Err(_) => {
                    network_failed = true;
                    break;
                }
            }
        } else if op.op_type == "delete" {
            let Some(tx_id) = op.tx_id else {
                let _ = remove_outbox(&op.op_id).await;
                continue;
            };
            if tx_id <= 0 {
                let _ = remove_outbox(&op.op_id).await;
                continue;
            }
            match api::delete_transaction(ledger_id, tx_id).await {
                Ok(()) => {
                    let _ = remove_outbox(&op.op_id).await;
                    synced += 1;
                }
                Err(_) => {
                    network_failed = true;
                    break;
                }
            }
        }
    }

    (synced, conflicts, network_failed)
}

/// Merge pending local outbox operations into the visible monthly transaction list.
pub fn merge_outbox_into_month_txs(
    mut base: Vec<TransactionDto>,
    outbox: &[OutboxOp],
    accounts: &[AccountDto],
    categories: &[CategoryDto],
    tags: &[TagDto],
    year: i32,
    month: u32,
    created_by_name: &str,
) -> Vec<TransactionDto> {
    let ym_prefix = format!("{year:04}-{month:02}");
    for op in outbox {
        if op.op_type == "delete" {
            if let Some(tid) = op.tx_id {
                base.retain(|t| t.id != tid);
            }
            continue;
        }
        if op.op_type == "upsert"
            && let Some(ref input) = op.payload
        {
            let occurred_local = input.occurred_local.replace('T', " ");
            let occurred_date = occurred_local
                .split(' ')
                .next()
                .unwrap_or("")
                .to_string();
            let matches_month = occurred_date.starts_with(&ym_prefix);

            // Remove previous copy if editing an existing tx or same client_uuid
            if let Some(tid) = op.tx_id {
                base.retain(|t| t.id != tid);
            }
            if let Some(ref cu) = op.client_uuid {
                base.retain(|t| t.client_uuid.as_deref() != Some(cu.as_str()));
            }
            if !matches_month {
                continue;
            }

            let acc_name = input
                .account_id
                .and_then(|aid| accounts.iter().find(|a| a.id == aid))
                .map(|a| a.display_name().to_string());
            let to_acc_name = input
                .to_account_id
                .and_then(|aid| accounts.iter().find(|a| a.id == aid))
                .map(|a| a.display_name().to_string());
            let cat = input
                .category_id
                .and_then(|cid| categories.iter().find(|c| c.id == cid));
            let cat_name = cat.map(|c| {
                if let Some(pid) = c.parent_id
                    && let Some(p) = categories.iter().find(|x| x.id == pid)
                {
                    format!("{}-{}", p.name, c.name)
                } else {
                    c.name.clone()
                }
            });
            let tx_tags: Vec<TagDto> = tags
                .iter()
                .filter(|tg| input.tag_ids.contains(&tg.id))
                .cloned()
                .collect();

            base.push(TransactionDto {
                id: op.tx_id.unwrap_or(-1),
                ledger_id: input.ledger_id,
                account_id: input.account_id,
                account_name: acc_name,
                to_account_id: input.to_account_id,
                to_account_name: to_acc_name,
                category_id: input.category_id,
                category_name: cat_name,
                category_icon: cat.map(|c| c.icon.clone()),
                category_color: cat.map(|c| c.color.clone()),
                tx_type: input.tx_type.clone(),
                amount_cents: input.amount_cents,
                discount_cents: input.discount_cents,
                refunded_cents: 0,
                currency: "CNY".to_string(),
                occurred_local: occurred_local.clone(),
                occurred_date,
                occurred_at_utc: occurred_local,
                merchant: input.merchant.clone(),
                note: input.note.clone(),
                created_by_name: created_by_name.to_string(),
                source: "manual".to_string(),
                status: "confirmed".to_string(),
                include_in_stats: input.include_in_stats,
                tags: tx_tags,
                refund_of_transaction_id: input.refund_of_transaction_id,
                possible_duplicate_of: None,
                raw_message_id: None,
                parse_method: None,
                matched_rule: None,
                client_uuid: op.client_uuid.clone(),
                version: op.expected_version.unwrap_or(1),
                updated_at_utc: String::new(),
                offline_pending: true,
            });
        }
    }

    base.sort_by(|a, b| {
        b.occurred_local
            .cmp(&a.occurred_local)
            .then_with(|| b.id.cmp(&a.id))
    });
    base
}

/// Filter full-ledger cached transactions to a specific local `(year, month)`.
pub fn filter_snapshot_month_txs(
    snapshot: &LedgerSyncSnapshotDto,
    year: i32,
    month: u32,
) -> Vec<TransactionDto> {
    let ym_prefix = format!("{year:04}-{month:02}");
    snapshot
        .transactions
        .iter()
        .filter(|t| t.occurred_date.starts_with(&ym_prefix))
        .cloned()
        .collect()
}

/// Compute monthly summary locally from a merged transaction list (used in offline mode).
pub fn compute_monthly_summary_local(
    year: i32,
    month: u32,
    txs: &[TransactionDto],
) -> MonthlySummaryDto {
    let mut gross_expense_cents = 0i64;
    let mut refunded_cents = 0i64;
    let mut income_cents = 0i64;
    let mut pending_count = 0i64;

    for t in txs {
        if t.status == "pending" {
            pending_count += 1;
        }
        if t.status != "confirmed" || !t.include_in_stats {
            continue;
        }
        match t.tx_type.as_str() {
            "expense" => {
                gross_expense_cents += t.amount_cents;
                refunded_cents += t.refunded_cents.min(t.amount_cents);
            }
            "refund" if t.refund_of_transaction_id.is_none() => {
                refunded_cents += t.amount_cents;
            }
            "income" => {
                income_cents += t.amount_cents;
            }
            _ => {}
        }
    }

    let net_expense_cents = (gross_expense_cents - refunded_cents).max(0);
    MonthlySummaryDto {
        year,
        month,
        gross_expense_cents,
        refunded_cents,
        net_expense_cents,
        income_cents,
        balance_cents: income_cents - net_expense_cents,
        pending_count,
    }
}

#[component]
pub fn ConflictResolverModal(
    conflicts: Vec<OutboxOp>,
    accounts: Vec<AccountDto>,
    categories: Vec<CategoryDto>,
    on_close: EventHandler<()>,
    on_resolved: EventHandler<()>,
) -> Element {
    let mut busy_op_id = use_signal(|| Option::<String>::None);
    let mut err_msg = use_signal(|| Option::<String>::None);

    rsx! {
        div { class: "sheet-backdrop", onclick: move |_| on_close.call(()),
            div {
                class: "sheet-panel",
                style: "max-height:85vh;display:flex;flex-direction:column;",
                onclick: move |ev| ev.stop_propagation(),
                div { class: "sheet-header",
                    h3 { class: "sheet-title", "同步冲突处理（{conflicts.len()} 笔）" }
                    button {
                        class: "icon-btn",
                        r#type: "button",
                        onclick: move |_| on_close.call(()),
                        Icon { name: "x", size: 16 }
                    }
                }
                p { style: "font-size:12px;color:var(--text-muted);margin:0 0 12px;line-height:1.5;",
                    "离线期间另一台设备也修改或删除了同一笔账单。请选择保留方式："
                }
                if let Some(err) = err_msg() {
                    div { class: "alert-error", "{err}" }
                }
                div { style: "overflow-y:auto;display:flex;flex-direction:column;gap:12px;",
                    for op in conflicts {
                        {
                            let op_id = op.op_id.clone();
                            let op_id_local = op_id.clone();
                            let op_id_server = op_id.clone();
                            let op_id_both = op_id.clone();
                            let is_busy = busy_op_id().as_deref() == Some(op_id.as_str());
                            let local_payload = op.payload.clone();
                            let server_tx = op.conflict_server_tx.clone();
                            let msg = op
                                .conflict_message
                                .clone()
                                .unwrap_or_else(|| "服务端版本已变更".to_string());

                            let local_summary = local_payload.as_ref().map(|p| {
                                let acc = p
                                    .account_id
                                    .and_then(|aid| accounts.iter().find(|a| a.id == aid))
                                    .map(|a| a.display_name().to_string())
                                    .unwrap_or_else(|| "未指定账户".to_string());
                                let cat = p
                                    .category_id
                                    .and_then(|cid| categories.iter().find(|c| c.id == cid))
                                    .map(|c| c.name.clone())
                                    .unwrap_or_else(|| tx_type_label(&p.tx_type).to_string());
                                (
                                    format!("¥{}", format_cents(p.amount_cents)),
                                    format!("{} · {} · {}", p.occurred_local.replace('T', " "), cat, acc),
                                    if !p.merchant.is_empty() { p.merchant.clone() } else { p.note.clone() },
                                )
                            });

                            let server_summary = server_tx.as_ref().map(|s| {
                                let acc = s.account_name.as_deref().unwrap_or("未指定账户");
                                let cat = s
                                    .category_name
                                    .as_deref()
                                    .unwrap_or_else(|| tx_type_label(&s.tx_type));
                                (
                                    format!("¥{} (v{})", format_cents(s.amount_cents), s.version),
                                    format!("{} · {} · {}", s.occurred_local, cat, acc),
                                    if !s.merchant.is_empty() { s.merchant.clone() } else { s.note.clone() },
                                )
                            });

                            let payload_for_overwrite = local_payload.clone();
                            let server_ver_for_overwrite = server_tx.as_ref().map(|s| s.version);
                            let payload_for_both = local_payload.clone();

                            rsx! {
                                div {
                                    key: "{op_id}",
                                    class: "card",
                                    style: "margin-bottom:0;padding:12px;border-color:rgba(245,158,11,0.45);",
                                    div { style: "font-size:12px;color:var(--pending);font-weight:600;margin-bottom:8px;",
                                        "{msg}"
                                    }
                                    div { style: "display:grid;grid-template-columns:1fr 1fr;gap:8px;margin-bottom:10px;",
                                        div { style: "padding:8px 10px;border-radius:10px;background:var(--primary-soft);",
                                            div { style: "font-size:11px;font-weight:700;color:var(--primary);margin-bottom:4px;", "本机离线版本" }
                                            if let Some((ref amt, ref meta, ref desc)) = local_summary {
                                                div { style: "font-size:15px;font-weight:700;", "{amt}" }
                                                div { style: "font-size:11px;color:var(--text-muted);margin-top:2px;", "{meta}" }
                                                if !desc.is_empty() {
                                                    div { style: "font-size:11px;margin-top:2px;", "{desc}" }
                                                }
                                            }
                                        }
                                        div { style: "padding:8px 10px;border-radius:10px;background:var(--surface-muted);",
                                            div { style: "font-size:11px;font-weight:700;color:var(--text-muted);margin-bottom:4px;", "服务器当前版本" }
                                            if let Some((ref amt, ref meta, ref desc)) = server_summary {
                                                div { style: "font-size:15px;font-weight:700;", "{amt}" }
                                                div { style: "font-size:11px;color:var(--text-muted);margin-top:2px;", "{meta}" }
                                                if !desc.is_empty() {
                                                    div { style: "font-size:11px;margin-top:2px;", "{desc}" }
                                                }
                                            } else {
                                                div { style: "font-size:12px;color:var(--expense);font-weight:600;", "已在服务端删除" }
                                            }
                                        }
                                    }
                                    div { style: "display:flex;gap:6px;flex-wrap:wrap;",
                                        button {
                                            r#type: "button",
                                            class: "btn btn-primary",
                                            style: "flex:1;padding:8px 10px;font-size:12px;",
                                            disabled: is_busy,
                                            onclick: move |_| {
                                                let Some(mut inp) = payload_for_overwrite.clone() else {
                                                    return;
                                                };
                                                if let Some(sv) = server_ver_for_overwrite {
                                                    inp.expected_version = Some(sv);
                                                } else {
                                                    // Deleted on server -> recreate cleanly with new uuid
                                                    inp.id = None;
                                                    inp.expected_version = None;
                                                }
                                                let oid = op_id_local.clone();
                                                busy_op_id.set(Some(oid.clone()));
                                                err_msg.set(None);
                                                spawn(async move {
                                                    if inp.id.is_none() {
                                                        inp.client_uuid = Some(gen_client_uuid().await);
                                                    }
                                                    match api::save_transaction_with_conflict(inp).await {
                                                        Ok(out) if !out.conflict => {
                                                            let _ = remove_outbox(&oid).await;
                                                            busy_op_id.set(None);
                                                            on_resolved.call(());
                                                        }
                                                        Ok(out) => {
                                                            busy_op_id.set(None);
                                                            err_msg.set(out.conflict_message);
                                                        }
                                                        Err(e) => {
                                                            busy_op_id.set(None);
                                                            err_msg.set(Some(e.to_string()));
                                                        }
                                                    }
                                                });
                                            },
                                            "以本机为准"
                                        }
                                        button {
                                            r#type: "button",
                                            class: "btn btn-secondary",
                                            style: "flex:1;padding:8px 10px;font-size:12px;",
                                            disabled: is_busy,
                                            onclick: move |_| {
                                                let oid = op_id_server.clone();
                                                busy_op_id.set(Some(oid.clone()));
                                                spawn(async move {
                                                    let _ = remove_outbox(&oid).await;
                                                    busy_op_id.set(None);
                                                    on_resolved.call(());
                                                });
                                            },
                                            "采用服务端"
                                        }
                                        if server_summary.is_some() {
                                            button {
                                                r#type: "button",
                                                class: "btn btn-secondary",
                                                style: "flex:1;padding:8px 10px;font-size:12px;",
                                                disabled: is_busy,
                                                onclick: move |_| {
                                                    let Some(mut inp) = payload_for_both.clone() else {
                                                        return;
                                                    };
                                                    inp.id = None;
                                                    inp.expected_version = None;
                                                    let oid = op_id_both.clone();
                                                    busy_op_id.set(Some(oid.clone()));
                                                    err_msg.set(None);
                                                    spawn(async move {
                                                        inp.client_uuid = Some(gen_client_uuid().await);
                                                        match api::save_transaction_with_conflict(inp).await {
                                                            Ok(_) => {
                                                                let _ = remove_outbox(&oid).await;
                                                                busy_op_id.set(None);
                                                                on_resolved.call(());
                                                            }
                                                            Err(e) => {
                                                                busy_op_id.set(None);
                                                                err_msg.set(Some(e.to_string()));
                                                            }
                                                        }
                                                    });
                                                },
                                                "保留两笔"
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
