# AGENTS.md

## 项目概览

LeLeLedger 是一个自托管的个人/家庭记账应用：以**接收邮件自动记账**（银行储蓄卡动账、信用卡消费/还款、手机短信及微信/支付宝转发通知）为核心，提供**适配手机界面的网页端**用于手动记账、核对与修改。

技术栈：Rust (edition 2024) + Dioxus 0.7 Fullstack（底层 Axum，SSR + WASM）+ Tailwind CSS + SQLite (`sqlx`)。

## 工具链与常用命令

当前本地环境：`rustc 1.100+`、`cargo`、`dioxus-cli` (`dx` 0.7.9)。

```bash
dx serve                        # 全栈开发服务器（SSR + WASM 热重载）
dx build --release              # 生产构建（服务端二进制 + 静态/WASM 资源）
cargo check                     # 快速类型检查
cargo test                      # 运行单元测试与集成测试
```

> 说明：项目尚处于早期搭建阶段，随着数据库迁移、配置文件或部署脚本落地，应同步更新本文件的命令与路径说明。

## 架构约定

### 1. 全栈 Feature 严格隔离
- Dioxus Fullstack 共用同一 crate 时，必须严格区分 `server` 与 `web` feature。
- 数据库 (`sqlx`)、IMAP 客户端、邮件解析、HTTP 客户端 (`reqwest`)、密码哈希、加密等服务端依赖**严禁**引入客户端 WASM 目标，避免编译失败或 WASM 体积膨胀。
- 客户端与服务端交互优先使用 Dioxus Server Functions (`#[server]`)；外部 Webhook、健康检查或静态导出等端点挂在底层 Axum Router 上。

### 2. 统一的入站消息管道
- 不自建 25 端口 SMTP 服务器（家庭宽带封锁 25 端口且动态 IP 无法稳定收信）。
- 后端抽象统一的 `InboundMessage` 模型：
  - **主入口**：后台 `tokio` 任务通过 IMAPS (993) 定时轮询 / IDLE 拉取邮件。
  - **扩展入口（P2）**：HTTPS Webhook 接口（经 EdgeOne + Caddy 反代），对接 SmsForwarder / Tasker / iOS 快捷指令。
- 解析流水线：`raw_messages` 落库与去重 → 本地规则引擎优先匹配 → 未命中时可选调用 OpenAI 兼容 LLM API 提取结构化 JSON → 生成待核对流水。

### 3. 部署与网络假设
- 目标环境为家庭实体机 Linux (`systemd`) + 同机 Caddy 反向代理 + IPv6 (`ddns-go`) + IPv4 (腾讯云 EdgeOne HTTPS)。
- 服务监听回环 HTTP，反向代理模式下信任本地代理头并禁用应用内 HTTPS 重定向。
- 公网可访问：所有业务页面与 API 必须受登录鉴权保护（Cookie Session + Argon2 密码哈希），动态响应避免被 CDN 错误缓存（设置 `Cache-Control: no-store`）。
- 用户配置的 IMAP 授权码、LLM API Key 等敏感凭据落库前必须加密存储，严禁明文日志输出。

### 4. 外部接入（Web API + MCP，对齐 `TaTaTask`）
- 入口挂在底层 Axum Router：`/api/v1`（分页 REST API）、`/mcp`（无状态 Streamable HTTP MCP 服务端）、`/openapi/v1.json`（OpenAPI 文档）。
- **认证隔离**：网页端使用 Cookie Session，外部 `/api/v1` 与 `/mcp` 显式使用 Bearer Token 鉴权并校验 `read` / `write` scope；严禁让 API Token 绕过 scope 校验访问网页端私有端点。
- **令牌安全与管理**：`api_tokens` 表仅存 SHA-256 摘要；提供设置页令牌管理界面以及 `--create-api-token` / `--list-api-tokens` CLI 命令。
- **复用业务层**：外部写操作与网页端共用同一业务服务层与 SQLite 事务；外部 DTO 时间统一使用 RFC 3339（带时区偏移）格式。
- **反代安全**：同机 Caddy + EdgeOne + IPv6 回源场景下，尊重受信任反代的 `Forwarded` 头，MCP 按公网来源检查，所有动态响应设置 `Cache-Control: no-store`。

## 数据模型与核心约束

使用单文件 SQLite，**数据库结构在初期即预留 P0–P2 全部扩展口**，避免后期破坏性迁移：

- **核心表规划**：
  - `users`：用户账号与时区偏好
  - `api_tokens`：外部接入 Bearer Token（仅存 SHA-256 摘要、支持 `read`/`write` scope、可选过期、最后使用时间、吊销时间）
  - `ledgers` & `ledger_members`：账本与家庭成员权限（`owner` / `editor` / `viewer`）
  - `accounts`：账户（储蓄卡/信用卡/支付宝/微信/现金等，含**卡号尾号**、别名、期初余额、信用卡账单日/还款日、归属人、归档标志）
  - `categories`：收支分类（单选主维度，含图标、颜色、排序）
  - `tags` & `transaction_tags`：多选标签（横向筛选维度，多对多关联）
  - `transactions`：核心流水（含 `ledger_id`、`created_by_user_id`、`account_id`、`to_account_id`、`category_id`、`type`、`amount_cents`、`currency`、`occurred_at`、`merchant`、`note`、`source`、`status`、`refund_of_transaction_id`、`possible_duplicate_of`）
  - `inbound_sources`：IMAP 邮箱配置 / Webhook Token 及默认目标账本
  - `raw_messages`：原始邮件/通知全文、`Message-ID` / 内容哈希去重、解析状态与错误日志
  - `parse_rules`：发件人/标题/正文匹配规则 → 账户、分类、类型、标签映射

- **金额精度（严禁违反）**：金额一律使用 **`i64` 整数分**（`amount_cents`）配合币种字段（默认 `CNY`），**绝对禁止**使用 `f32`/`f64` 存储或累加金额。
- **时间基准**：数据库一律存 **UTC**；前端展示与按日/按月统计汇总必须按用户时区（默认 `Asia/Shanghai`）换算。

## 关键业务规则（不显而易见）

1. **账本极简体验**：底层始终关联 `ledger_id`，但当用户只有 1 个账本时，前端默认隐藏账本切换入口；仅在存在多个账本时显示切换器。
2. **交易类型与统计口径**：
   - 区分 `Expense`（支出）、`Income`（收入）、`Transfer`（内部转账/信用卡还款）、`Refund`（退款）。
   - **信用卡还款 / 账户互转**记为 `Transfer`，不计入月度支出或收入。
   - **退款关联原账单**：允许部分退款、多次退款及跨账户退款；消费统计与图表统一按**净支出（原支出 − 关联退款）**计算，退款不计入收入；账户余额按真实资金流计算。
3. **双重通知去重**：支付宝/微信通知与银行动账通知常对同一笔消费触发两条记录。入库时检查同账本 ±5 分钟内、同金额、同类型的已有记录，命中则标记 `possible_duplicate_of`，在「待核对」界面提示用户一键合并或忽略。
4. **原始消息可追溯**：所有邮件/通知先写入 `raw_messages`（按 `Message-ID` / 内容哈希去重）再解析，保留原文以便排错、手工补录或规则更新后重新解析。
5. **移动端优先**：UI 以手机竖屏单手操作为核心设计（底部 Tab 导航、快捷记账、响应式原生 SVG 图表），桌面端做自适应扩展。

## 视觉与主题色规范

延续 `TaTaTask` 的清透极简风格（Auto / Light / Dark 模式切换），主色调采用 **晴空钴蓝（Cobalt Blue）**：

- **Light（亮色）**：Primary `#2563EB` · Secondary `#1D4ED8` · Appbar Bg `#FFFFFF` · Appbar Text `#172554`
- **Dark（暗色）**：Primary `#60A5FA` · Secondary `#3B82F6` · Appbar Bg `#0F1A2E` · Appbar Text `#DBEAFE`
- **收支语义色**：支出玫瑰红（`#E11D48` / `#FB7185`）、收入翡翠绿（`#10B981` / `#34D399`）、转账/还款石板灰（`#64748B` / `#94A3B8`）、待核对琥珀黄（`#F59E0B`）。
- **品牌素材**：图标与 `LeLeLedger` 标题艺术字采用手绘笔刷/花体风格（与 `TaTaTask` 家族统一），存放于 `assets/` 目录。

## 开发优先级

- **P0（当前优先）**：Dioxus Fullstack + SQLite 骨架、登录鉴权、账户与分类管理、手机端手动记账/修改/删除、IMAP 邮件拉取 + 规则解析 + 待核对确认闭环。
- **P1**：OpenAI 兼容 LLM 兜底解析、疑似重复合并、Tag 标签与多维筛选、退款关联原账单与净支出统计、Web API (`/api/v1`) 与 MCP (`/mcp`) 外部接入。
- **P2**：纯 SVG 响应式消费图表、家庭多用户/多账本切换与成员对比、HTTP Webhook 通知转发入口、PWA 与数据导出。

## 版本号、CI/CD 与部署约定

对齐 `TaTaTask` 的自动发版与一键更新机制：

- **版本号规范**：采用 SemVer，以 Git Tag `vX.Y.Z`（如 `v0.1.0`）作为发布版本唯一真相源。
- **版本注入**：服务端与 CLI 优先读取编译期环境变量 `LELELEDGER_VERSION`（CI 发版时由 Tag 注入），未设置时回退到 `CARGO_PKG_VERSION`；支持 `--version` 与 `--migrate-only` 命令行参数（供更新脚本在启服前执行 SQLite 迁移）。
- **自动发版（`.github/workflows/release.yml`）**：推送 `v*` 标签 → 在 `ubuntu-latest` 上使用 `dx build --release` 构建 linux-x64 服务端二进制与 `public/` 静态/WASM 资源 → 附带 `deploy/leleledger.service` 打包为 `leleledger-<VERSION>-linux-x64.tar.gz` → 通过 `softprops/action-gh-release` 自动创建 GitHub Release 并生成 Release Notes。
- **一键部署与更新（`deploy/`）**：
  - 部署目录：`/opt/leleledger`，运行用户：`leleledger`，服务：`leleledger.service`。
  - `deploy/update.sh`：支持脚本自更新（`SCRIPT_VERSION`）、通过 `/releases/latest` 重定向获取最新 Tag（避免 GitHub API 限流）、比对 `/opt/leleledger/VERSION`、备份配置文件、停服解压、执行 `./leleledger --migrate-only`、重载并启动 `systemd` 服务。
  - `deploy/uninstall.sh`：清理服务与安装文件。

## Git 约定

- 采用与 `TaTaTask` 一致的**单主线模式**：以 `master` 为唯一长期主分支，按需从 `master` 切出短期 `feature/*` / `fix/*` 分支开发并合并回 `master`（不维护长期 `dev` 分支）。
- 在 `master` 上推送 `v*` 标签即触发自动发版。
- SQLite 数据库文件（`*.db`、`*.db-shm`、`*.db-wal`）与本地密钥配置（`.env` 等）必须保持 gitignore，禁止提交到仓库。
