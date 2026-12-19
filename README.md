# rwsl — 用 Rust 重写的 WSL 用户态

[![CI](https://github.com/gyy147852qq-boop/rwsl/actions/workflows/ci.yml/badge.svg)](https://github.com/gyy147852qq-boop/rwsl/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

`rwsl` 是对 Windows Subsystem for Linux（WSL）**用户态层**的原生 Rust 重写，**零外部 crate 依赖**（只用标准库 + 手写 FFI 声明）。

它不调用 `wsl.exe`，也不链接 `wslapi.dll`，而是像微软自己的客户端那样，直接通过 COM 接口 `ILxssUserSession` 与后台服务 `wslservice.exe` 通信：

```
rwsl (Rust)  ──COM/ILxssUserSession──▶  wslservice.exe ──▶  WSL 2 虚拟机 / WSL 1 进程
   │
   ├─ rwsl      命令行：-d / -u / --cd / -e / -l / -v / -t / --shutdown / --status / --version …
   ├─ rwslpath  wslpath 的重实现（-a / -u / -w / -m）
   └─ .wslconfig / /etc/wsl.conf 的解析器（rwsl-core）
```

## 它到底重写了什么、没重写什么

| 层 | 微软原版 | rwsl |
|---|---|---|
| CLI 客户端（`wsl.exe`） | C++ | ✅ 用 Rust 重写（`rwsl`、`rwslpath`） |
| 服务客户端 / COM 封送调用（`lxssclient.cpp`、`svccomm.cpp`） | C++ | ✅ 用 Rust 重写（`rwsl-service`：vtable 直调、安全上下文切换、错误解码） |
| 终端原生化（`ConsoleState.cpp`） | C++ | ✅ 用 Rust 重写（VT 输入 / 输出、代码页切换、窗口尺寸同步） |
| socket 中继（`relay.cpp`） | C++ | ✅ 用 Rust 重写（stdin / stdout / stderr / control / interop 五个通道） |
| `wslpath` | C | ✅ 用 Rust 重写（`rwsl-core::wslpath`，行为对照过真实 `wslpath`） |
| 路径 / 尺寸 / 配置文件解析 | C++ | ✅ 用 Rust 重写（`rwsl-core`） |
| 服务端 `wslservice.exe`、WSL 2 轻量虚拟机、Linux 内核、init / relay（guest 侧）、ext4 VHDX | C/C++/Rust 混合 | ❌ 仍由微软组件承担 |

换句话说：**从你的命令行到 WSL 服务之间的一切都是 Rust 写的**；虚拟机、内核和发行版文件系统本身仍由已安装的 WSL 提供。`rwsl` 的定位是 WSL 的"客户端 / 前端"重写，而不是重新发明虚拟机。

## 安装与构建

需要 **Windows 10 2004+ / Windows 11**，已安装 WSL（MSI / Store 版 WSL 3.x 最佳，也兼容系统自带组件）。

```powershell
# 从源码构建（只需要 Rust 工具链，没有任何第三方依赖要下载）
cargo build --release
# 产物：target\release\rwsl.exe 与 target\release\rwslpath.exe
```

或者直接下载 Releases 里的 `rwsl-v0.1.0-windows-x64.zip`，解压后把目录加入 `PATH`。

## 用法

`rwsl` 的参数语法与 `wsl.exe` 兼容：选项在前，第一个非选项 token 就是要在 Linux 里执行的命令。

```powershell
rwsl                              # 在默认发行版里启动交互式 shell
rwsl -d Ubuntu-24.04 -- uname -a  # 在指定发行版里执行命令
rwsl -d Ubuntu-24.04 -u root -e ls -la /root    # -e：直接执行，不经过默认 shell
rwsl -d Ubuntu-24.04 --cd /tmp -- ls            # 指定 Linux 工作目录
rwsl -d Ubuntu-24.04 --cd D:\WSL\Distro -- ls   # Windows 路径会被自动转换
rwsl -l -v                        # 列出全部发行版（* 默认，状态，WSL 版本）
rwsl -l --running -q              # 只列正在运行的，只输出名字
rwsl --status                     # 默认发行版 / 默认版本
rwsl --version                    # rwsl 自身版本 + 已安装 WSL 版本 / 内核版本 / Windows 版本
rwsl -t Ubuntu-24.04              # 终止发行版
rwsl --shutdown                   # 关闭 WSL 虚拟机
rwsl -s kali-linux                # 设置默认发行版
rwsl --set-default-version 2      # 新发行版的默认 WSL 版本
rwsl --unregister Ubuntu-24.04    # 注销（删除）发行版
```

`rwslpath` 与 `wslpath` 行为一致：

```powershell
rwslpath 'C:\Users\Administrator'            # → /mnt/c/Users/Administrator
rwslpath -w '/home/me'                       # → \\wsl.localhost\Ubuntu-24.04\home\me
rwslpath -m '/mnt/d/a b'                     # → D:/a b
rwslpath -a 'relative\path'                  # 先按当前目录补全再转换
```

`rwsl --help` / `rwslpath -h` 可查看完整说明。`--import`、`--export`、`--install` 等较重的管理动词暂未实现，会明确提示改用系统 `wsl.exe`。

## 它是怎么工作的

### 1. 直接调用 `ILxssUserSession`（`crates/rwsl-service/src/com.rs`）

`wslservice.exe` 是进程外 COM 服务器，它的接口定义在微软开源的 `microsoft/WSL` 仓库里（`src/windows/service/inc/wslservice.idl`，MIT 许可）。只要按 IDL 顺序排列 vtable 槽位，注册好的 proxy/stub 就会替我们完成跨进程封送：

```text
IUnknown              0 QueryInterface   1 AddRef   2 Release
ILxssUserSession      3 CreateInstance    …            15 EnumerateDistributions
                     16 CreateLxProcess   …            23 Shutdown  (共 27 个槽位)
```

连接步骤与 `svccomm.cpp` 完全一致：

1. `CoInitializeEx(COINIT_MULTITHREADED)` + `CoInitializeSecurity(…, RPC_C_IMP_LEVEL_IMPERSONATE, …, EOAC_STATIC_CLOAKING, …)`；
2. `CoCreateInstance(CLSID a9b7a1b9-0671-405c-95f1-e0612cb4ce7e, CLSCTX_LOCAL_SERVER)`，若精简版 WSL 未安装则回退到系统自带的 `4f476546-b412-4579-b64c-123df331e3d6`；服务冷启动失败时重试；
3. `QueryInterface(IClientSecurity)` → `QueryBlanket` → `SetBlanket(…, IMPERSONATE, caps | EOAC_DYNAMIC_CLOAKING)`，让服务能模拟调用者来复制句柄、访问当前用户的注册表。

服务返回的错误信息（`LXSS_ERROR_INFO`）会被取出并转成可读文本，例如 `0x80040302 → distribution not found`。

### 2. 启动进程（`crates/rwsl-service/src/launch.rs`）

`CreateLxProcess` 的参数与 `wsl.exe` 相同：UTF-8 的 argv、UTF-16 的工作目录与环境块、`%PATH%` 展开、标准句柄类型（控制台句柄 → `LxssHandleConsole`，管道/文件 → `LxssHandleInput` / `LxssHandleOutput` + 句柄值）、启动标志 `ENABLE_INTEROP | TRANSLATE_ENVIRONMENT`（`--shell-type login` 时加 `SHELL_LOGIN`）。

- **WSL 2**：服务不返回进程句柄，而是返回 5 个 socket —— `stdin`、`stdout`、`stderr`、`control`、`interop`。`rwsl` 起线程做双向中继；`control` 通道保持打开并转发终端尺寸变化（`LxInitMessageWindowSizeChanged`，20 字节）；主线程按 `MESSAGE_HEADER` 帧读取 `interop` 通道，收到 `LxInitMessageExitStatus`（type 9）后把消息原样回发作为确认，并返回其中的退出码。
- **WSL 1**：返回真实进程句柄，`WaitForSingleObject` 后按 `WIFEXITED` 规则解码等待状态。

### 3. 终端（`crates/rwsl-service/src/console.rs`）

进入时保存 `CONIN$` / `CONOUT$` 的模式与代码页并切到 UTF-8：输入开启窗口事件与 VT 输入、关闭回显 / 行输入 / 处理输入；输出开启 VT 处理与 `DISABLE_NEWLINE_AUTO_RETURN`（不支持则回退）。退出时全部恢复，对应 WSL 的 `ConsoleState.cpp`。

### 4. `rwsl-core`（跨平台，纯 Rust，可在任何系统上跑测试）

- `wslpath`：Windows ↔ WSL 路径转换，含 `\\wsl$\` / `\\wsl.localhost\`、`/mnt/<盘符>`、`..` 归一化、相对路径规则，与真实 `wslpath` 的 20 多条用例逐条对照；
- `guid`：Win32 `GUID` 内存布局与文本互转，及 `CLSID_/IID_` 常量；
- `distro`：`LxssDistributionState`、`LXSS_DISTRO_FLAGS_*` 与列表标签；
- `config`：`.wslconfig`（`[wsl2]`、`[experimental]`…）与 `/etc/wsl.conf`（`[boot]`、`[automount]`、`[network]`、`[interop]`、`[user]`）解析；
- `size`：`8GB` / `512MB` 之类的大小解析与格式化。

## 工程结构

```
rwsl/
├── Cargo.toml                 # workspace（release: LTO、strip、opt-level="s"、panic=abort）
├── crates/
│   ├── rwsl-core/             # 跨平台：wslpath / guid / distro / config / size
│   ├── rwsl-service/          # Windows：COM 客户端、注册表、控制台、进程启动与中继
│   └── rwsl-cli/              # 两个可执行文件：rwsl 与 rwslpath（手写参数解析）
└── .github/workflows/         # ci.yml（测试 + clippy + 构建）与 release.yml（打 tag 自动发版）
```

## 测试

```powershell
cargo test --workspace          # rwsl-core + rwsl-cli 参数解析共 37 个单元测试
cargo clippy --workspace --all-targets -- -D warnings
```

- 在 Linux 上也能跑 `cargo test -p rwsl-core -p rwsl-cli`（不含 Windows 专用模块）；
- `cargo check --workspace --target x86_64-pc-windows-gnu` 可对 Windows 专用代码做类型检查。

## 已知限制

- 0.1 版本未实现：`--import` / `--export` / `--install` / `--update` / `--mount` / `--unmount` / `--set-version` / `--debug-shell`；
- WSL 2 的 Windows 互操作（在 Linux 里执行 `.exe`，`LxInitMessageCreateProcessUtilityVm`）未实现，收到该消息时忽略；
- `ILxssUserSession` 是微软的内部接口，跨 WSL 版本可能变化；本项目按 WSL 3.x（MSI / Store 版）的 IDL 实现，服务端仍是已安装的 WSL，因此只应与它自带的客户端版本配套使用；
- 已在 Windows 11 25H2（build 26200）+ WSL 3.0.1.0 上对照 `wsl.exe` 与 `wslpath` 验证，其他 WSL 版本未测试。

## 许可

MIT，见 [LICENSE](LICENSE)。`wslservice.idl` 中的接口定义来自 [microsoft/WSL](https://github.com/microsoft/WSL)（MIT License，Copyright (c) Microsoft Corporation）。
