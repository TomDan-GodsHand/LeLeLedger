<p align="center">
  <img src="assets/logo.png" alt="LeLeLedger" height="80" />
</p>

<h1 align="center">LeLeLedger · 乐乐记账</h1>

<p align="center">
  <strong>自托管的个人与家庭自动记账应用</strong><br>
  邮件/Webhook 自动记账、离线优先 PWA、单二进制轻量部署。你的账本你做主。
</p>

<p align="center">
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-Edition%202024-dea584?logo=rust" alt="Rust" /></a>
  <a href="https://dioxuslabs.com/"><img src="https://img.shields.io/badge/Dioxus-0.7%20Fullstack-e96020" alt="Dioxus 0.7" /></a>
  <a href="https://github.com/TomDan-GodsHand/LeLeLedger/actions"><img src="https://img.shields.io/badge/build-passing-brightgreen.svg" alt="Build" /></a>
  <img src="https://img.shields.io/badge/platform-linux--x64-blueviolet?logo=linux" alt="Platform" />
  <img src="https://img.shields.io/badge/database-SQLite-003b57?logo=sqlite" alt="SQLite" />
</p>

---

## 特性

<table>
<tr><td width="50%">

### 记账与流水管理
- **4 种交易类型** — 支出 / 收入 / 转账（含信用卡还款）/ 退款
- **移动端优先** — 专为手机竖屏单手操作设计的快捷记账、按日流水与抽屉编辑
- **退款与折扣** — 支持部分/多次退款关联原支出（折叠展示并按**净支出**统计），支持支出优惠折扣记录
- **多维筛选** — 按时间、账户、分类、多标签与关键词组合过滤并实时汇总

### 账户与信用卡管理
- **多类型账户** — 储蓄卡、信用卡、支付宝、微信、现金等，金额全程 `i64` 整数分存储无精度误差
- **卡号加密匹配** — 支持别名与加密存储卡号/尾号，自动关联动账通知
- **信用卡账单** — 账单日/还款日周期、还款提醒、一键快捷还款与刷卡免年费进度追踪

### 二级分类与多标签
- **层级分类** — 支持二级收支分类、图标配色与常用分类收藏
- **多选标签** — 横向 Tag 维度自由组合，跨分类统计消费

### 多账本与家庭协作
- **多成员权限** — 支持家庭多用户、`owner` / `editor` / `viewer` 账本权限隔离与管理员用户面板
- **单账本零负担** — 仅有一个账本时默认隐藏切换器

</td><td width="50%">

### 自动记账管道
- **多渠道入站** — 支持 IMAPS (993) 轮询、Outlook Microsoft Graph API 多文件夹拉取，以及 HTTPS Webhook（对接 SmsForwarder / Tasker / iOS 快捷指令）
- **规则 + LLM 双引擎** — 本地正则规则优先匹配，未命中时自动调用 OpenAI 兼容 LLM API 兜底提取（支持招行日账单多笔拆分）
- **可追溯与去重** — 原始消息存档去重、展示正则/LLM 解析方式徽章与解析日志；±5 分钟同额双重通知自动标疑并支持一键合并

### 实时同步与消息推送
- **SSE 实时同步** — 服务端推送通道，多标签/多设备记账即时刷新
- **Web Push 通知** — 基于 VAPID + RFC 8291，自动记账入库实时推送到手机端提醒核对

### 离线优先 PWA
- **原生级体验** — 可安装至手机主屏幕，亮/暗/自动主题切换
- **离线队列与容灾** — 断网时本地暂存记账队列，联网自动同步与冲突解决，支持本地容灾恢复

### 统计、导出与外部接入
- **统计大盘** — 纯 SVG 响应式收支趋势、分类环形图与下钻明细、净结余统计与 CSV 导出
- **Web API & MCP** — 提供 `/api/v1` REST API、`/openapi/v1.json` 与 `/mcp` 无状态 Streamable HTTP MCP 服务端，使用 Bearer Token（`read`/`write` scope）鉴权

</td></tr>
</table>

---

## 技术栈

| 类别     | 选型                                                        |
| -------- | ----------------------------------------------------------- |
| 语言     | Rust (Edition 2024)                                         |
| 全栈框架 | [Dioxus 0.7](https://dioxuslabs.com/) Fullstack (Axum + SSR/WASM) |
| 样式图表 | CSS + 响应式原生 SVG                                        |
| 实时推送 | Server-Sent Events (SSE) + Web Push (VAPID / RFC 8291)      |
| 数据库   | SQLite (`sqlx` 0.8，单文件免运维，内置迁移)                 |
| 邮件拉取 | IMAPS (`async-imap` + `mail-parser`) + Outlook Microsoft Graph API |
| 认证安全 | Cookie Session + Argon2 密码哈希 + AES-GCM 敏感凭据加密 + SHA-256 API Token |
| 部署     | 单进程自托管，`linux-x64`，systemd 管理                     |
| CI/CD    | GitHub Actions，tag 驱动自动构建 Release                    |

---

## 快速开始

### 前置条件

- [Rust](https://www.rust-lang.org/)（1.99+，含 `wasm32-unknown-unknown` target）
- [Dioxus CLI (`dx`)](https://dioxuslabs.com/) 0.7.x

### 开发运行

```bash
git clone https://github.com/TomDan-GodsHand/LeLeLedger.git
cd LeLeLedger

# 复制环境变量模板（按需修改端口与数据库路径）
cp .env.example .env

# 安装 WASM target（如尚未安装）
rustup target add wasm32-unknown-unknown

# 启动本地全栈开发服务器（热重载，启动时自动执行 SQLite 迁移）
dx serve
```

默认监听 `http://127.0.0.1:9878`（由 `.env` 中的 `IP` / `PORT` 控制）。

### 常用 CLI 命令

```bash
# 查看版本号
./leleledger --version

# 仅执行数据库迁移后退出（用于部署脚本）
./leleledger --migrate-only

# 创建外部 API / MCP Bearer Token（默认 scopes: read,write）
./leleledger --create-api-token <username> <token_name> [read|read,write]

# 查看已有 API Token 列表
./leleledger --list-api-tokens
```

---

## 外部 API 与 MCP 接入

LeLeLedger 在底层 Axum 路由上提供面向脚本、自动化工具与 AI Agent 的外部接口（独立于网页端 Cookie Session，使用 `Authorization: Bearer <token>` 鉴权并严格校验 `read` / `write` scope）：

| 端点 | 说明 |
| ---- | ---- |
| `/api/v1/...` | 分页 REST API（账本、账户、分类、标签、交易、月度汇总、统计、通知入站等） |
| `/mcp` | 无状态 Streamable HTTP MCP 服务端，可直接接入支持 MCP 的 AI 客户端 |
| `/openapi/v1.json` | OpenAPI 规范文档 |

令牌可在网页端设置页创建与吊销，也可通过 CLI `--create-api-token` 生成；数据库仅保存 SHA-256 摘要。

---

## 部署到生产环境 (linux-x64)

### 一键更新脚本（推荐）

```bash
curl -sL https://raw.githubusercontent.com/TomDan-GodsHand/LeLeLedger/master/deploy/update.sh -o update.sh
chmod +x update.sh
sudo ./update.sh
```

`update.sh` 自动完成：

1. **自更新检查** — 脚本先检查自身是否有新版本
2. 通过 GitHub Release 最新标签下载 `linux-x64` 压缩包
3. 备份当前版本和配置文件
4. 停止服务 → 解压二进制与 `public/` 资源 → 还原配置
5. 运行数据库迁移 (`./leleledger --migrate-only`)
6. 设置权限 → 安装/重载 systemd → 启动服务

以后每次发新版只需 `sudo ./update.sh`。

### 手动部署

```bash
dx bundle --release --platform web --fullstack

sudo mkdir -p /opt/leleledger
# 将 target/dx 下的服务端二进制与 public/ 目录复制到 /opt/leleledger
sudo cp .env.example /opt/leleledger/.env
sudo useradd -r -s /usr/sbin/nologin leleledger
sudo chown -R leleledger:leleledger /opt/leleledger
sudo chmod +x /opt/leleledger/leleledger

sudo cp deploy/leleledger.service /usr/lib/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now leleledger
```

### 定时自动更新

```ini
# /etc/systemd/system/leleledger-update.service
[Unit]
Description=Update LeLeLedger
[Service]
Type=oneshot
ExecStart=/usr/local/bin/update-leleledger

# /etc/systemd/system/leleledger-update.timer
[Unit]
Description=Weekly LeLeLedger update check
[Timer]
OnCalendar=weekly
Persistent=true
[Install]
WantedBy=timers.target
```

```bash
sudo cp update.sh /usr/local/bin/update-leleledger
sudo systemctl enable --now leleledger-update.timer
```

### 日志

```bash
journalctl -u leleledger -f
```

### 卸载

```bash
curl -sL https://raw.githubusercontent.com/TomDan-GodsHand/LeLeLedger/master/deploy/uninstall.sh -o uninstall.sh
chmod +x uninstall.sh
sudo ./uninstall.sh
```

### 反向代理

生产环境建议由 Caddy / nginx 反代，应用只监听本地回环 HTTP（默认 `127.0.0.1:9878`）。

**1. 在 `/opt/leleledger/.env` 中开启反代模式（systemd 服务文件已默认设置）：**

```env
LELELEDGER_DB_PATH=leleledger.db
IP=127.0.0.1
PORT=9878
LELELEDGER_REVERSE_PROXY=true
RUST_LOG=info,leleledger=info
```

- `LELELEDGER_REVERSE_PROXY=true` → 信任本地反代传递的 `X-Forwarded-For` / `X-Forwarded-Proto` / `Host` 头，证书由反代层处理。

**2. nginx 反代配置示例：**

```nginx
server {
    listen 443 ssl http2;
    server_name your-domain.com;

    location / {
        proxy_pass http://127.0.0.1:9878;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
    }

    # SSE 实时同步通道需关闭代理缓冲
    location /api/events {
        proxy_pass http://127.0.0.1:9878;
        proxy_http_version 1.1;
        proxy_set_header Connection "";
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_buffering off;
        proxy_cache off;
        proxy_read_timeout 3600s;
    }
}
```

---

## 项目结构

```
LeLeLedger/
├── Cargo.toml
├── Dioxus.toml
├── .env.example
├── .github/workflows/release.yml     # CI/CD 自动构建与发版
├── deploy/
│   ├── update.sh                     # 一键部署/更新脚本
│   ├── uninstall.sh                  # 卸载脚本
│   └── leleledger.service            # systemd 单元文件
│
├── assets/                           # Logo、PWA 图标与全局样式
├── migrations/                       # SQLite 数据库迁移脚本 (0001 ~ 0010)
│
└── src/
    ├── main.rs                       # 应用入口、Axum 路由与 CLI 分发
    ├── api.rs                        # Dioxus Server Functions (#[server])
    ├── models.rs                     # 共享数据结构与常量
    ├── server/                       # 服务端模块（严格隔离在 server feature）
    │   ├── auth.rs                   # Cookie Session 与 Argon2 密码鉴权
    │   ├── external_auth.rs          # Bearer Token 与 scope 校验
    │   ├── cli.rs                    # CLI 参数 (--version / --migrate-only / token)
    │   ├── crypto.rs                 # AES-GCM 敏感凭据加密
    │   ├── db.rs                     # SQLite 连接池与自动迁移
    │   ├── ledger.rs                 # 核心账本、账户、流水、统计业务层
    │   ├── imap_sync.rs              # IMAPS 邮件拉取后台任务
    │   ├── outlook_graph.rs          # Outlook Microsoft Graph API 同步
    │   ├── parser.rs                 # 规则解析、账单拆分与重复检测
    │   ├── llm.rs                    # OpenAI 兼容 LLM 兜底解析
    │   ├── realtime.rs               # SSE 多端实时推送
    │   ├── web_push.rs               # Web Push (VAPID / RFC 8291) 推送
    │   ├── rest_api.rs               # /api/v1 REST API 与 OpenAPI 文档
    │   ├── mcp.rs                    # /mcp Streamable HTTP MCP 服务端
    │   └── export.rs                 # CSV 导出
    └── ui/                           # 前端组件与页面（SSR + WASM）
        ├── home.rs                   # 流水首页与多维筛选
        ├── editor.rs                 # 快捷记账、编辑、退款与折扣
        ├── accounts.rs               # 账户与信用卡账单/还款管理
        ├── auto_ledger.rs            # 邮箱/Webhook、规则、LLM 与解析日志
        ├── stats.rs                  # 响应式 SVG 图表与统计大盘
        ├── drawer_pages.rs           # 分类、标签、账本、成员、Token 与设置抽屉
        └── offline.rs                # 离线优先队列、冲突解决与本地容灾
```

---

## 发布流程

项目采用单主线模式（`master`），推送版本标签触发 GitHub Actions 自动构建：

```bash
git tag v0.14.0
git push origin v0.14.0
```

工作流自动完成：
1. 以标签版本号注入 `LELELEDGER_VERSION`
2. `dx bundle --release --platform web --fullstack` 构建 `linux-x64` 服务端二进制与 `public/` 资源
3. 打包 `leleledger-{version}-linux-x64.tar.gz`（含 `leleledger.service` 与 `.env.example`）
4. 创建 GitHub Release 并自动生成 Release Notes

---

## Roadmap

- [x] 单二进制全栈架构（Rust + Dioxus 0.7 + SQLite）
- [x] 用户认证与管理员用户管理（Cookie Session + Argon2）
- [x] 账户与信用卡管理（加密卡号、账单周期、还款提醒、快捷还款、免年费追踪）
- [x] 移动端优先快捷记账、二级分类收藏、多选标签与多维筛选
- [x] 退款关联原账单（净支出统计与折叠展示）+ 支出优惠折扣
- [x] 自动记账管道（IMAPS + Outlook Graph + Webhook + 本地规则 + LLM 兜底 + 解析日志）
- [x] 疑似重复交易检测与一键合并
- [x] 多账本与家庭成员权限隔离
- [x] 响应式原生 SVG 统计大盘与 CSV 导出
- [x] Web API (`/api/v1`)、OpenAPI (`/openapi/v1.json`) 与 MCP (`/mcp`) 外部接入
- [x] SSE 多端实时同步 + Web Push 通知推送
- [x] 离线优先 PWA（离线队列、冲突解决、本地容灾）
- [x] `linux-x64` 一键部署脚本与 GitHub Actions 自动发版
- [ ] Docker 镜像

---

## 贡献

欢迎提交 Issue 和 Pull Request。

1. Fork 本仓库
2. 创建特性分支 (`git checkout -b feature/amazing-feature`)
3. 提交改动 (`git commit -m 'Add amazing feature'`)
4. 推送到分支 (`git push origin feature/amazing-feature`)
5. 创建 Pull Request
