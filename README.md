# LeLeLedger

自托管的个人与家庭记账应用：以 **接收邮件自动记账** 为核心，同时提供 **移动端优先（Mobile-First）的网页端** 用于手动记账、核对与修改。

使用 **Rust + Dioxus Fullstack** 构建为单个轻量级二进制文件，搭配 SQLite，适合长期部署在家用实体机或低配服务器上。

## 核心特性与路线图

> 数据表结构在初期即预留完整扩展能力，功能按 **P0 → P1 → P2** 分期落地。

### P0（MVP：核心闭环）
- **单二进制部署与鉴权**：Rust + Dioxus 0.7 Fullstack + SQLite + Cookie Session 登录鉴权。
- **账户与分类管理**：手动添加储蓄卡、信用卡、支付宝、微信、现金等账户（支持配置卡号尾号用于自动匹配）与自定义收支分类。
- **移动端网页手动记账**：适配手机屏幕的快速记账（支出 / 收入 / 转账）、按日流水列表、点击编辑与删除。
- **IMAP 邮件接收与规则解析**：后台常驻 IMAP 拉取任务，原始邮件存档去重，基于发件人/关键词/正则规则自动解析银行动账、信用卡通知及手机转发的短信/支付宝/微信通知，并在手机端「待核对」列表一键确认或微调。

### P1（日常体验增强）
- **LLM API 兜底解析**：规则未命中的非结构化邮件自动调用兼容 OpenAI 格式的接口（如 DeepSeek / 通义 / Gemini / 本地 Ollama）提取结构化账单。
- **疑似重复交易合并**：自动识别支付宝/微信通知与银行卡动账通知产生的双重记录，支持一键合并。
- **标签（Tag）与多维筛选**：多选标签系统，支持按时间、账户、分类、多个标签、关键词组合筛选并实时汇总。
- **退款关联原账单**：支持部分退款与多次退款关联到具体原支出，统计口径自动按**净支出**计算，账户余额按真实资金流计算。
- **Web API 与 MCP 外部接入**：对齐 `TaTaTask`，提供 `/api/v1` 分页 REST API、`/mcp` 无状态 Streamable HTTP MCP 服务与 `/openapi/v1.json`，使用 Bearer Token（`read`/`write` scope，SHA-256 摘要存储）鉴权，方便个人脚本、自动化设施与 AI 客户端直接查询和记账。

### P2（可视化与家庭扩展）
- **消费统计图表**：纯 SVG 响应式图表（月/年收支趋势、分类环形图与下钻明细、标签与账户排行）。
- **家庭多用户与多账本**：多成员协作、个人/家庭账本权限隔离与成员消费对比（单账本默认隐藏切换器，零额外操作负担）。
- **HTTP Webhook 与 PWA**：开放 Webhook 接口直连手机通知转发工具（SmsForwarder / Tasker / iOS 快捷指令）、完善 PWA 主屏幕体验与 CSV 数据导出。

## 技术栈

| 层级 | 选型 |
|---|---|
| 语言与框架 | Rust (edition 2024) + Dioxus 0.7 Fullstack (Axum + SSR/WASM) |
| 样式与图表 | Tailwind CSS + 响应式原生 SVG |
| 数据库 | SQLite (`sqlx`)，单文件免运维 |
| 邮件接收 | IMAP (`async-imap` + `mail-parser`)，后期扩展 HTTP Webhook |
| 认证安全 | Cookie Session + Argon2 密码哈希 |

## 部署架构与自动发版

专为家庭实体机自托管设计（无需云服务器或开放 25 端口）：

- **出站拉取邮件**：服务主动通过 IMAPS (993) 拉取邮箱，不受家庭宽带封锁 25 端口、动态 IP 或 CDN 代理影响；断网恢复后自动补拉不丢账。
- **公网 Web 访问**：Linux `systemd` 托管单二进制监听回环 HTTP，经由同机 Caddy 反向代理，配合 IPv6 (`ddns-go`) 与 IPv4 (EdgeOne HTTPS) 提供公网访问。
- **版本号与自动发版**：采用语义化版本（SemVer）并以 Git Tag `vX.Y.Z` 驱动发布。推送 `v*` 标签后，GitHub Actions 自动构建 `linux-x64` 发布包（`leleledger-<version>-linux-x64.tar.gz`，含服务端二进制、`public/` 静态与 WASM 资源及 `systemd` 服务文件）并创建 GitHub Release。
- **一键更新**：实体机部署目录为 `/opt/leleledger`，通过 `deploy/update.sh` 检查最新 Release、备份配置、更新程序、自动执行 `--migrate-only` 数据库迁移并重启服务。

## 开发环境与常用命令

前置要求：Rust 1.100+、`dioxus-cli` (`dx` 0.7.x)。

```bash
# 启动本地全栈开发服务器（热重载）
dx serve

# 构建生产发布版本
dx build --release

# 运行测试与检查
cargo check
cargo test
```

## 分支说明

采用单主线模式：以 `master` 为唯一长期主分支，功能与修复按需使用短期 `feature/*`、`fix/*` 分支开发后合并回 `master`，在 `master` 打 `v*` 标签自动发版。
