# ADR-0003：使用 cargo-dist 构建跨平台发布产物

- 状态：Accepted
- 日期：2026-12-24
- 决策者：维护者

## 背景

- 项目已开源在 GitHub，需要让用户方便地下载并使用各平台二进制，而不是全部要求从源码构建。
- 发布范围覆盖 macOS（Apple Silicon / Intel）、Linux（x86_64 / aarch64）与 Windows（x86_64），并希望提供归档、校验和与一键安装脚本。
- 手工维护多平台构建矩阵、打包与 GitHub Release 上传脚本成本高，且容易与 Cargo 元数据脱节。

## 决策

- 使用 `cargo-dist` 0.32.0（CLI 为 `dist`）管理发布配置与 GitHub Actions 工作流：
  - 根目录 `dist-workspace.toml` 声明目标三元组 `aarch64-apple-darwin`、`x86_64-apple-darwin`、`aarch64-unknown-linux-gnu`、`x86_64-unknown-linux-gnu`、`x86_64-pc-windows-msvc`，以及 `shell`、`powershell` 安装脚本；通过 `github-custom-runners` 将 `aarch64-apple-darwin` 指向 `macos-latest`（cargo-dist 默认的 `macos-14` 已于 2026-11-02 退役，`macos-15` 在免费公共 runner 上排队过久）。
  - `.github/workflows/release.yml` 由 `dist generate` 生成；推送 `v*` 版本 tag 时自动构建、上传产物并创建 GitHub Release。
  - `Cargo.toml` 保留 `publish = false`（不发布到 crates.io），通过 `[package.metadata.dist] dist = true` 明确允许 dist 发布二进制，并补充 `repository` 元数据。
- 现有 `.github/workflows/ci.yml` 的校验与安全检查保持不变，发布流程独立在 `release.yml`。

## 备选方案

- 手工编写 GitHub Actions 多平台矩阵与 `gh release upload` 脚本：可控但维护成本高，安装脚本和校验和需要自研。
- 使用 GoReleaser 等面向其他生态的发布工具：对 Rust/Cargo 多目标支持不如 cargo-dist 直接。
- 仅发布 Linux 二进制或要求用户源码构建：不满足跨平台与下载即用的目标。

## 后果

- 每次发布需先升级 `Cargo.toml` 版本并推送对应的 `vX.Y.Z` tag；`dist` 会解析版本并校验工作区状态。
- 首次运行会引入 GitHub Actions 发布工作流和 `dist` 缓存；Windows/macOS 构建在 GitHub 托管 runner 上完成。
- `dist generate` 负责保持 `release.yml` 与 `dist-workspace.toml` 同步；升级 cargo-dist 时需重新生成并提交工作流。
- 安装脚本默认从最新 GitHub Release 下载对应平台产物；无发布时下载链接不可用。

## 验证与回滚

- 验证：`dist plan` 能列出全部 5 个平台归档、安装脚本与校验和；本地 `dist build --target x86_64-unknown-linux-gnu` 可生成产物；推送 tag 后 GitHub Actions 发布工作流成功创建 Release。
- 回滚：删除 `dist-workspace.toml`、`.github/workflows/release.yml` 与 `Cargo.toml` 中的 `repository` / `[package.metadata.dist]` / `[profile.dist]`，即可恢复为仅 CI 校验、无自动发布的状态。
