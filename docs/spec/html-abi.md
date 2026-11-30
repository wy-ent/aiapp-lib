# aiapp HTML ABI v1（可执行规格）

状态：草案 v1 · 2026-11-30 · 适用 `ui.mode = "html"` 的应用
归属：本文件是**公开标准**（与包格式同层），实现分布在 `aiapp-engine` / 各端宿主 / 基础库。

---

## 1. 范围

规定三件事：

1. 应用 wasm 与宿主的**函数接口**（加载、初始化、动作、取视图）；
2. 应用返回的 **HTML 片段**允许什么、禁止什么；
3. 宿主如何**注入、隔离、取语义树、处理错误**。

不规定：样式设计、组件库、审核策略、市场规则（见 `PLAN.md`）。

---

## 2. 包结构

```
app.aiapp/
├── aiapp.json        # 必须：ui.mode="html"、入口、权限、能力
├── main.wasm         # 必须：实现第 3 节导出
└── resources/        # 可选：图片/字体/样式，路径以 resources/ 为根
```

`aiapp.json` 相关字段：

```json
{
  "abi": "aiapp-html/1",
  "ui": { "mode": "html" },
  "entry": { "init": "aiapp_init", "action": "aiapp_on_action", "view": "aiapp_view" },
  "permissions": ["storage", "notifications"],
  "limits": { "view_bytes": 262144, "state_bytes": 65536 }
}
```

> **manifest v1 命名说明**：`entry` 在既有清单里已是 wasm 入口文件名（`main.wasm`），
> 因此导出表在 v1 中写成同结构的 `exports: { init, action, view }`；两者语义相同，宿主必须都接受。

---

## 3. wasm 导出（必需）

| 导出 | 签名 | 说明 |
|---|---|---|
| `aiapp_abi_version` | `() -> i32` | 必须返回 `1` |
| `aiapp_alloc` | `(len: i32) -> i32` | 申请输入缓冲区，返回指针；失败返回 0 |
| `aiapp_free` | `(ptr: i32) -> u32?` | 可选；未导出时宿主不回收 |
| `aiapp_init` | `() -> i32` | 初始化；0=成功 |
| `aiapp_on_action` | `(ptr: i32, len: i32) -> i32` | 处理动作 JSON；0=成功 |
| `aiapp_view` | `() -> i32` | 生成视图；0=成功 |
| `aiapp_out_ptr` | `() -> i32` | 最近一次成功调用的输出缓冲区指针 |
| `aiapp_out_len` | `() -> i32` | 输出字节长度 |

规则：

- 输出缓冲区**在下一次调用前有效**，宿主必须先拷贝再调用；
- 所有字符串均为 **UTF-8 JSON**；
- 任何导出缺失或 `abi_version != 1` → 宿主拒绝加载（错误码 `E_ABI`）。

### 3.1 调用序列

```
mount:   alloc(state?) → init() → view() → 读 out → 注入
action:  alloc(action_json) → on_action(ptr,len) → view() → 读 out → 替换
resize:  view() → 读 out → 替换（state 不变）
```

---

## 4. 数据格式

### 4.1 State

- 应用自定义 JSON 对象，**必须可序列化**（禁止把业务状态藏在 wasm 堆里，否则流转失效）；
- 大小 ≤ `limits.state_bytes`（默认 64KB）；
- 宿主不解释 state，只在快照/流转时透传。

### 4.2 Action

```json
{ "name": "toggle", "args": { "id": "a1" }, "ts": 1764500000 }
```

- `name`：与 `data-action` 一致；
- `args`：字符串键值，值只能是 string / number / boolean；
- 大小 ≤ 4KB；`ts` 由宿主填，应用不得依赖。

### 4.3 View

- `view()` 的输出是 **HTML 片段**（不是完整文档），UTF-8；
- 大小 ≤ `limits.view_bytes`（默认 256KB），节点数 ≤ 5000，嵌套深度 ≤ 32；
- 超限 → 宿主截断并报 `E_VIEW_TOO_LARGE`，显示降级卡片。

---

## 5. HTML 片段约束

### 5.1 允许

`div span p h1-h6 ul ol li a(img) button input(checkbox/radio/text) textarea select option img picture source
table thead tbody tr th td section header footer main nav aside label strong em code pre hr br
style(内联样式表，受 5.2 的 CSS 限制) svg(静态，含 g/path/circle/rect/line/polyline/polygon/ellipse/defs/linearGradient/stop)`

属性：`class id style data-* aria-* role title alt src href width height type value placeholder disabled checked
name for colspan rowspan`，以及静态 SVG 的 `viewBox fill stroke stroke-width d xmlns preserveAspectRatio x y cx cy r rx ry points`。

> 实现即规范：允许集合以 `aiapp-format` 的 `html::ALLOWED_TAGS` / `html::ALLOWED_ATTRS` 为准，
> 任何新增都必须同步本节与 `docs/spec` 版本号。

### 5.2 禁止（静态校验拒绝 + 运行时剥离）

| 禁止项 | 原因 |
|---|---|
| `<script>`、`on*` 事件属性 | 任意代码执行 |
| `<iframe> <object> <embed> <base> <meta http-equiv=refresh>` | 嵌套/跳转绕过 |
| `javascript:` / `data:text/html` URL | XSS |
| `<form action>` 指向外部、`<a target=_blank>` | 出站导航 |
| CSS：`@import`、`behavior`、`-moz-binding`、`url()` 指向非白名单域 | 外链与老式执行 |
| 外部字体/图片（不在 `permissions.network.domains` 内） | 数据外带 |

### 5.3 资源引用

- 只能用相对路径（`resources/...`）或白名单域；
- 单文件 ≤ 2MB，单应用资源总量 ≤ 10MB；
- 图片必须有 `alt` 或 `aria-label`（无障碍与语义树）。

---

## 6. 事件协议（data-action）

```html
<button data-action="toggle" data-args='{"id":"a1"}'>完成</button>
<a data-action="openLink" data-args='{"url":"https://example.com"}'>店铺</a>
```

规则：

1. 宿主监听容器内 `click`，向上找最近的 `[data-action]`；
2. `data-args` 必须是 **JSON 对象**，解析失败 → 丢弃并记 `E_ACTION_ARGS`；
3. 宿主合成 Action（第 4.2 节）→ 调 `aiapp_on_action` → `aiapp_view` → 替换容器；
4. 所有默认行为被拦截（链接不跳转、表单不提交）；外链必须由应用声明 `openLink` 动作，宿主确认后打开；
5. v1 只支持 `click`；`change`/`input` 预留 `data-event`，未实现时忽略；
6. 同一动作 200ms 内重复触发做去抖（防连点）。

---

## 7. 渲染与更新

- **v1：整片段替换**（`innerHTML`），宿主保留 `data-preserve-scroll` 元素的 `scrollTop`；
- 替换后恢复焦点：`data-focus-key` 相同的元素重新聚焦；
- 主题变化（深浅色/字号）由宿主重新注入 CSS 变量并触发一次 `view()`；
- 应用不得读写 `window`/`document`（无 JS，天然满足）。

---

## 8. 宿主隔离（强制）

### 8.1 Web 端

```html
<iframe sandbox="" referrerpolicy="no-referrer" srcdoc="..."></iframe>
```

- **不得**包含 `allow-same-origin`、`allow-scripts`、`allow-top-navigation`；
- `srcdoc` 内注入 CSP：

```
default-src 'none';
img-src 'self' data: https://<白名单域>;
style-src 'unsafe-inline';
font-src 'self' data:;
connect-src 'none';
script-src 'none';
base-uri 'none';
form-action 'none';
frame-ancestors 'none';
```

### 8.2 原生壳（macOS/Windows/Android/iOS/车机）

- **每个应用一个独立 WebView 实例**，不使用共享 DOM；
- 关闭 JavaScript：Android `javaScriptEnabled=false`；iOS `allowsContentJavaScript=false`；
- 禁止导航：拦截非 `about:blank` / `app://` 的请求；
- 禁止文件访问与本地存储持久化（storage 走 HostApi）；
- 拦截所有外部请求，仅放行白名单域（按 `permissions.network.domains`）。

---

## 9. 语义树（供 agent / 无障碍 / 审核）

宿主在**注入前**从 HTML 字符串解析（不依赖 DOM）：

```json
{
  "role": "screen", "name": "我的待办",
  "children": [
    { "role": "list", "children": [
      { "role": "item", "name": "完成周报", "state": {"checked": true},
        "actions": [{ "name": "toggle", "args": { "id": "a1" } }] }
    ]},
    { "role": "button", "name": "新增待办",
      "actions": [{ "name": "add", "args": {} }] }
  ]
}
```

映射规则：

| HTML | role | name 来源 |
|---|---|---|
| `h1-h6` | heading | 文本 |
| `button` | button | 文本 / aria-label |
| `a[href]` | link | 文本 |
| `input[type=checkbox]` | checkbox | label / aria-label |
| `ul/ol` | list | — |
| `li` | item | 文本 |
| `img` | image | alt |
| `table` | table | 表头首行 |

缺少 `alt` 的 `img`、缺 `label` 的 `input` → 审核告警（不阻断）。

---

## 10. 错误与降级

| 码 | 场景 | 宿主行为 |
|---|---|---|
| `E_ABI` | 导出缺失 / 版本不符 | 拒绝安装 |
| `E_INIT` | `init` 返回非 0 | 显示错误卡片 + 重试 |
| `E_ACTION` | `on_action` 返回非 0 | 保留旧视图，提示操作失败 |
| `E_TRAP` | wasm trap / 超时（epoch） | 终止实例，显示“应用异常”，上报崩溃 |
| `E_VIEW_TOO_LARGE` | 超体积/节点数 | 截断 + 降级卡片 |
| `E_BAD_HTML` | 命中禁用标签 | 剥离该节点 + 记日志 |

崩溃策略：单应用 24h 内 3 次 `E_TRAP` → 自动禁用并提示更新。

---

## 11. 资源限制（宿主强制）

| 项 | 默认 | 可配 |
|---|---|---|
| wasm 线性内存上限 | 64MB | 是 |
| 单次调用 fuel | 10M 指令 | 是 |
| 单次调用超时（epoch） | 100ms | 是 |
| action 频率 | 20 次/秒 | 是 |
| 视图体积 / 节点数 | 256KB / 5000 | 是 |
| 资源总量 | 10MB | 是 |

---

## 12. 版本与兼容

- `abi: "aiapp-html/1"`；宿主支持 N 与 N-1；
- 新增可选属性向后兼容；破坏性变更必须升主版本；
- 未知 `data-*` 属性一律忽略；
- 应用不得依赖宿主 CSS 类名或 DOM 结构（只依赖 `var(--*)` 主题变量）。

---

## 13. 一致性测试（实现必须通过）

1. **列表 + 动作回环**：点击 → `on_action` → 视图更新，DOM 文本变化；
2. **表单**：输入框 `value` 回填、checkbox 状态；
3. **长列表**：1000 项渲染时间与滚动可用性（html 模式交给浏览器，目标 60fps）；
4. **超限**：视图超 256KB 触发降级；
5. **禁用标签**：`<script>` 被剥离且记录 `E_BAD_HTML`；
6. **XSS 样本**：`javascript:` 链接、`onerror` 属性不执行；
7. **隔离**：iframe 内无法访问宿主 `parent.document`；
8. **语义树**：按钮/列表/输入的可访问名称正确；
9. **主题**：切换深浅色后颜色变化、对比度达标；
10. **错误**：`init` 返回非 0 时显示错误卡片且可重试。

### 13.1 参考实现

- 静态校验 / 剥离 / 语义树：`aiapp-format::html`（`cargo test -p aiapp-format`，覆盖 2/5/6/8/9 项中可静态验证的部分）。
- 命令行：`aiapp html <fragment.html> --semantic --clean --domain cdn.example.com`，失败退出码 1。
- 第 1/3/4/7/10 项需要宿主运行时（`aiapp-engine` + 各端 WebView 容器，TASKS A17）配合。

---

## 15. 两条 UI 轨与执行位置

应用始终是 `main.wasm`；浏览器与原生壳都由各自引擎执行同一份模块，差别只在 `view()` 的返回类型：

| `ui.mode` | `view()` 返回 | 浏览器（WebView） | 原生（自绘） |
|---|---|---|---|
| `html`（默认） | HTML 片段 | ✅ JS 引擎执行 wasm | ✅ 可选（WebView 或自绘） |
| `tree` | `UiNode` 树 | —（等自绘宿主） | ✅ |
| `both` | 两种都提供 | ✅ 走 html | ✅ 走 tree |

**不存在“MoonBit 应用不能在浏览器跑”这回事**：wasm 由浏览器的 WebAssembly 引擎执行，主线程只负责 text 桥与注入。

## 16. MoonBit（wasm-gc）文本桥 v1（已验证）

wasm-gc 没有线性内存，因此字符串通过“码元访问器”交换；线性内存模块（Rust/C）继续用第 3 节的 `aiapp_alloc` + `memory`。

MoonBit 侧：

```
pkgtype(kind: "foreign_library")     # cmd/main/moon.pkg
#export_name("aiapp_view")
pub fn app_view() -> Int { ... }
```

导出集合（已用 `moon build --target wasm-gc` 实测）：

| 导出 | 说明 |
|---|---|
| `aiapp_abi_version` / `aiapp_init` / `aiapp_view` / `aiapp_on_action` | 同第 3 节 |
| `aiapp_out_len() -> i32` + `aiapp_out_at(i) -> i32` | 输出为 UTF-16 码元序列 |
| `aiapp_in_begin(len)` + `aiapp_in_push(unit)` | 宿主在 `on_action` 前逐码元写入 action JSON |

宿主实现：`aiapp-client/crates/vue/frontend/src/shared/wasmView.ts`（检测 ABI → 执行 → 读输出 → 注入沙箱 iframe；`data-action` 通过 `postMessage` 回灌）。

---

## 17. 最小示例

```moonbit
struct State { title : String; items : Array[Item] }

fn init() -> State { { title: "我的待办", items: [] } }

fn on_action(state : State, action : String) -> State {
  // 解析 action JSON 后更新 state（略）
  state
}

fn view(state : State) -> String {
  let lis = state.items.map(fn(i) {
    "<li data-action=\"toggle\" data-args='{\"id\":\"" + i.id + "\"}'>" + i.text + "</li>"
  }).join("")
  "<div class=\"page\"><h1>" + state.title + "</h1><ul>" + lis + "</ul>" +
  "<button data-action=\"add\">新增</button></div>"
}
```

对应的 HTML 输出必须通过第 5 节静态校验与第 13 节一致性测试。
