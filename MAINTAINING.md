# 维护说明 / Maintainer Guide

> 适用：`aiapp-lib` 维护者。目标：10 分钟内完成构建、测试、发布和排查。

## 1. 这个仓是什么

开源核心：应用包格式、校验器、渲染引擎、宿主桥接、打包工具、CLI，以及生成器契约。

闭源 Pro（真实生成、运营后台、商业化）在独立私有仓 `aiapp-pro`，不要合并进来。

## 2. 环境

- Rust 1.75+
- MoonBit 工具链（只在跑生成/编译相关测试时需要）
- Node.js 18+（只在改前端示例或文档站点时需要）

## 3. 本地开发

```bash
cargo build --workspace
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

只跑某个 crate：

```bash
cargo test -p aiapp-format
cargo test -p aiapp-render
```

## 4. 目录职责

| 目录 | 职责 |
|---|---|
| `crates/aiapp-format` | `.aiapp` 包格式、manifest、校验 |
| `crates/aiapp-engine` | 逻辑层与 WASM 执行 |
| `crates/aiapp-render` | WebView / 自绘渲染后端 |
| `crates/aiapp-host-bridge` | 宿主 C-ABI 桥接 |
| `crates/aiapp-pack` | Tauri / Capacitor 打包 |
| `crates/aiapp-cli` | `aiapp new/dev/validate/pack` |
| `crates/aiapp-gen` | 生成契约 + 开发期 mock |
| `crates/aiapp-build` | 构建流水线 |

## 5. 发布

1. 更新 `Cargo.toml` 里的 workspace 版本。
2. 跑完整测试和许可证检查。
3. 提交后打 tag：`git tag vX.Y.Z && git push origin vX.Y.Z`。
4. 下游用 tag 或 rev 钉住依赖，不要跟 `dev` 漂。

## 6. 许可证审计

```bash
cargo deny check licenses
python3 scripts/check-licenses.py
```

- 白名单在 `deny.toml`，只放宽松许可。
- 新增依赖先看 `license` 字段；MPL/LGPL/EPL/CDDL 需要单独评审并加 exception。
- 发版前重新生成清单：`python3 scripts/check-licenses.py --markdown THIRD-PARTY-LICENSES.md`。

## 7. 不要提交

- `target/`、`_build/`、`data/`、`.env`
- 本地生成的 `.aiapp` 包和测试产物
- 模型 key、内网地址、客户数据

## 8. 常见问题

- `cargo test` 报 MoonBit 相关失败：先确认 `moon` 在 PATH，或只跑不依赖 MoonBit 的 crate。
- 下游编译失败：先核对 tag/rev 和 `Cargo.lock`，不要用浮动分支。
- 校验器误报：先看 `aiapp-format` 的 golden 语料，再改规则，改完补测试。

## 9. 提交约定

`feat:` / `fix:` / `docs:` / `chore:` / `refactor:` 开头，一句话说清做了什么。中文或英文都可以，同一个 PR 保持一致。

---

# English

> For `aiapp-lib` maintainers. Goal: build, test, release, and debug within 10 minutes.

## 1. What this repo is

The open-source core: package format, validator, render engine, host bridge, packaging tools, CLI, and the generation contract.

The closed-source Pro service (real generation, admin console, billing) lives in the private `aiapp-pro` repo. Do not merge it here.

## 2. Requirements

- Rust 1.75+
- MoonBit toolchain (only for generation/build tests)
- Node.js 18+ (only for frontend samples or docs)

## 3. Local development

```bash
cargo build --workspace
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

Single crate:

```bash
cargo test -p aiapp-format
cargo test -p aiapp-render
```

## 4. Crate map

| Crate | Responsibility |
|---|---|
| `aiapp-format` | `.aiapp` format, manifest, validation |
| `aiapp-engine` | Logic layer and WASM execution |
| `aiapp-render` | WebView / native render backends |
| `aiapp-host-bridge` | Host C-ABI bridge |
| `aiapp-pack` | Tauri / Capacitor packaging |
| `aiapp-cli` | `aiapp new/dev/validate/pack` |
| `aiapp-gen` | Generation contract + dev mock |
| `aiapp-build` | Build pipeline |

## 5. Release

1. Bump the workspace version in `Cargo.toml`.
2. Run the full test suite and the license gate.
3. Commit, then tag: `git tag vX.Y.Z && git push origin vX.Y.Z`.
4. Downstream consumers pin a tag or rev, never a floating branch.

## 6. License gate

```bash
cargo deny check licenses
python3 scripts/check-licenses.py
```

- The allow list lives in `deny.toml` and contains permissive licenses only.
- Check the `license` field before adding a dependency. MPL/LGPL/EPL/CDDL need review and an explicit exception.
- Refresh the inventory before a release: `python3 scripts/check-licenses.py --markdown THIRD-PARTY-LICENSES.md`.

## 7. Never commit

- `target/`, `_build/`, `data/`, `.env`
- Locally generated `.aiapp` packages or test artifacts
- Model keys, internal hosts, customer data

## 8. Troubleshooting

- MoonBit-related test failures: confirm `moon` is on PATH, or run only crates that do not need it.
- Downstream build failures: verify the pinned tag/rev and `Cargo.lock`; do not track a floating branch.
- Validator false positives: inspect the `aiapp-format` golden corpus, change the rule, and add a test.

## 9. Commit style

Start with `feat:`, `fix:`, `docs:`, `chore:`, or `refactor:` and state the change in one line. Chinese or English is fine; keep one PR consistent.
