# 贡献指南 / Contributing

> 先读 [MAINTAINING.md](MAINTAINING.md)：构建、测试、发布和许可证规则都在那里。

## 提 Issue

- 说清使用场景、复现步骤、期望结果、实际结果。
- 附上系统、版本和相关日志。
- 不要贴模型 Key、客户数据、内网地址。

## 提 PR

1. 从 `dev` 切分支：`git checkout -b fix/short-name`
2. 改完跑：

   ```bash
   cargo test --workspace
   cargo fmt --all --check
   python3 scripts/check-licenses.py
   ```

3. 提交信息用 `feat:` / `fix:` / `docs:` / `chore:` 开头，一句话说清。
4. PR 描述写三件事：改了什么、为什么改、怎么验证。

## 许可证

新增依赖先看 `license` 字段。GPL / AGPL / SSPL 不要引入；MPL / LGPL / EPL 先开 issue 讨论，再决定是否加 exception。

## 安全

发现安全问题不要公开提 issue。走 GitHub Security Advisory，或私下联系维护者。

---

# Contributing

> Read [MAINTAINING.md](MAINTAINING.md) first: build, test, release, and license rules live there.

## Issues

- Describe the scenario, reproduction steps, expected result, and actual result.
- Include OS, version, and relevant logs.
- Never paste model keys, customer data, or internal hosts.

## Pull requests

1. Branch from `dev`: `git checkout -b fix/short-name`
2. Before opening the PR:

   ```bash
   cargo test --workspace
   cargo fmt --all --check
   python3 scripts/check-licenses.py
   ```

3. Start the commit message with `feat:`, `fix:`, `docs:`, or `chore:`.
4. The PR description should cover what changed, why, and how it was verified.

## Licenses

Check the `license` field before adding a dependency. Do not introduce GPL / AGPL / SSPL. Open an issue before adding MPL / LGPL / EPL, then decide on an exception.

## Security

Do not open a public issue for security problems. Use GitHub Security Advisory or contact a maintainer privately.
