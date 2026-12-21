# rwsl — 用 Rust 重写的 WSL 用户态

[![CI](https://github.com/gyy147852qq-boop/rwsl/actions/workflows/ci.yml/badge.svg)](https://github.com/gyy147852qq-boop/rwsl/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

`rwsl` 是对 Windows Subsystem for Linux（WSL）**用户态层**的原生 Rust 重写，**零外部 crate 依赖**（只用标准库 + 手写 FFI 声明）。

它不调用 `wsl.exe`，也不链接 `wslapi.dll`，而是像微软自己的客户端那样，直接通过 COM 接口 `ILxssUserSession` 与后台服务 `wslservice.exe` 通信：

```
rwsl (Rust)  ──COM/ILxssUserSession──▶  wslservice.exe ──▶  WSL 2 虚拟机 / WSL 1 进程
   │
   ├─ rwsl      命令行：-d / --distribution-id / --system / -u / --cd / -e / -l / -l -o / -v / -t / --shutdown / --status / --version / --debug-shell / --export / --import / --import-in-place / --set-version / --manage / --mount / --unmount …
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
| 发行版管理（导出 / 导入 / 版本转换 / 移动 / 扩容 / 压缩 / 稀疏 / 默认用户） | C++（`wsl.exe` 管理命令） | ✅ 用 Rust 重写（`rwsl-service::transfer`，含服务 stderr 的管道中继） |
| 磁盘挂载（`--mount` / `--unmount`：物理磁盘、VHD/VHDX、分区、挂载选项） | C++（`wsl.exe` 的 `Mount`/`Unmount`） | ✅ 用 Rust 重写（`AttachDisk` / `MountDisk` / `DetachDisk`） |
| Windows 互操作（在 Linux 里直接执行 `.exe`：从 WSL 2 启动 Windows 进程并中继 stdin/stdout/stderr） | C++（`wsl.exe` 的 `interop.cpp`） | ✅ 用 Rust 重写（`rwsl-service::interop`：Hyper-V socket + `CreateProcessW`；tty 下走 ConPTY：`CreatePseudoConsole` + `STARTUPINFOEXW` + `ResizePseudoConsole`，不可用时回退管道模式） |
| 服务端 `wslservice.exe`、WSL 2 轻量虚拟机、Linux 内核、init / relay（guest 侧）、ext4 VHDX | C/C++/Rust 混合 | ❌ 仍由微软组件承担 |

换句话说：**从你的命令行到 WSL 服务之间的一切都是 Rust 写的**；虚拟机、内核和发行版文件系统本身仍由已安装的 WSL 提供。`rwsl` 的定位是 WSL 的"客户端 / 前端"重写，而不是重新发明虚拟机。

## 安装与构建

需要 **Windows 10 2004+ / Windows 11**，已安装 WSL（MSI / Store 版 WSL 3.x 最佳，也兼容系统自带组件）。

```powershell
# 从源码构建（只需要 Rust 工具链，没有任何第三方依赖要下载）
cargo build --release
# 产物：target\release\rwsl.exe 与 target\release\rwslpath.exe
```

或者直接下载 Releases 里的 `rwsl-v0.22.0-windows-x64.zip`，解压后把目录加入 `PATH`。

## 用法

`rwsl` 的参数语法与 `wsl.exe` 兼容：选项在前，第一个非选项 token 就是要在 Linux 里执行的命令。

```powershell
rwsl                              # 在默认发行版里启动交互式登录 shell（与 wsl.exe 一致）
rwsl -d Ubuntu-24.04 -- uname -a  # 在指定发行版里执行命令
rwsl -d Ubuntu-24.04 -u root -e ls -la /root    # -e：直接执行，不经过默认 shell
rwsl -d Ubuntu-24.04 --cd /tmp -- ls            # 指定 Linux 工作目录
rwsl -d Ubuntu-24.04 --cd D:\WSL\Distro -- ls   # Windows 路径会被自动转换
rwsl --distribution-id "{c5038509-52a8-4103-92b5-2009af74e2ba}" -- uname -a  # 按发行版 GUID 选择（带不带花括号/连字符均可）
rwsl --system -- sh -c 'id -un'   # 在 WSLg 系统发行版里执行命令（默认用户 wslg；可搭配 -u root）
rwsl -l                           # 列出全部发行版（标题行 + 名称，默认项带 (默认值)）
rwsl -l -v                        # 表格：* 默认，英文状态（Running/Stopped），WSL 版本
rwsl -l --running -q              # 只列正在运行的，只输出名字
rwsl -l -o                        # 在线列出可安装的发行版（同 wsl.exe --list --online）
rwsl --status                     # 默认发行版 / 默认版本
rwsl --version                    # rwsl 自身版本 + 完整 WSL 版本信息（同 wsl.exe --version 的 7 行）
rwsl -v                           # 顶层 -v 等同 --version（--list 之后的 -v 仍是详细列表）
rwsl -t Ubuntu-24.04              # 终止发行版
rwsl --shutdown                   # 关闭 WSL 虚拟机
rwsl --shutdown --force           # 强制终止交互进程后再关闭 WSL 虚拟机
rwsl -s kali-linux                # 设置默认发行版
rwsl --set-default-version 2      # 新发行版的默认 WSL 版本
rwsl --unregister Ubuntu-24.04    # 注销（删除）发行版
```

### 发行版管理（0.2 新增）

```powershell
# 导出 / 导入：默认 tar，也支持 tar.gz、tar.xz、VHD；文件写 "-" 表示 stdout/stdin 管道
rwsl --export Ubuntu-24.04 D:\backup\ubuntu.tar
rwsl --export Ubuntu-24.04 D:\backup\ubuntu.tar.gz --format tar.gz
rwsl --import MyUbuntu D:\WSL\MyUbuntu D:\backup\ubuntu.tar --version 2
rwsl --import MyUbuntu D:\WSL\MyUbuntu - --version 2 < D:\backup\ubuntu.tar
rwsl --import-in-place MyUbuntu D:\WSL\MyUbuntu\ext4.vhdx   # 就地导入已有 ext4 VHDX（不复制磁盘）

rwsl --set-version Ubuntu-24.04 1        # WSL 2 → WSL 1，反向同理

# --manage：针对已注册发行版的单步维护操作（一次一个动作）
rwsl --manage Ubuntu-24.04 --set-default-user alice
rwsl --manage Ubuntu-24.04 --resize 2TB
rwsl --manage Ubuntu-24.04 --move D:\WSL\Ubuntu-moved
rwsl --manage Ubuntu-24.04 --compact
rwsl --manage Ubuntu-24.04 --set-sparse true               # 需 VHD 位于稀疏磁盘，否则提示加 --allow-unsafe
rwsl --manage Ubuntu-24.04 -s true --allow-unsafe
rwsl --manage Ubuntu-24.04 --set-sparse false              # 改回前先 rwsl --shutdown
```

`--import` 默认带 `--no-oobe` 语义（不启动首次登录初始化），与 `wsl.exe --import` 的默认行为一致；`--vhd` 等价于 `--format vhd`。`--resize` / `--set-sparse` 需要发行版完全停止，必要时先执行 `rwsl --shutdown`；`--set-sparse` 的短别名 `-s` 与 `wsl.exe --help` 一致（如 `rwsl --manage Ubuntu-24.04 -s true --allow-unsafe`）。

### 磁盘挂载（0.3 新增）

```powershell
# 挂载 VHD/VHDX 里的 ext4 分区（默认自动选分区，挂载到 /mnt/wsl/<名称>）
rwsl --mount D:\disks\data.vhdx --vhd
rwsl --mount D:\disks\data.vhdx --vhd --name mydata

# 指定分区、文件系统类型和挂载选项（选项透传给 Linux mount）
rwsl --mount D:\disks\data.vhdx --vhd --partition 0 --type ext4 --options ro

# 只把磁盘作为块设备附加到 WSL 2，不挂载（之后可在发行版里自己 lsblk / mkfs / mount）
rwsl --mount D:\disks\data.vhdx --vhd --bare

# 挂载物理磁盘（需要管理员权限；\\.\PhysicalDriveN 的写法原样传给服务）
rwsl --mount \\.\PhysicalDrive2 --partition 2 --type ntfs

# 卸载并分离磁盘；省略磁盘表示分离所有已挂载磁盘
rwsl --unmount D:\disks\data.vhdx
rwsl --unmount
```

`--mount` 的短选项与 `wsl.exe` 一致：`-b`（bare）、`-n`（name）、`-t`（type）、`-o`（options）、`-p`（partition）；也支持 `--name=...` 写法。挂载失败时会打印 Linux 错误码（如 `Linux error 19` = 设备不存在），退出码与 `wsl.exe` 相同。

### Windows 互操作（0.4 新增）

由 `rwsl` 启动的 WSL 2 会话里可以直接执行 Windows `.exe`，与 `wsl.exe` 完全等价（Linux 侧通过 `binfmt_misc` 把 PE 程序交给会话的互操作通道处理）：

```powershell
# 直接运行 Windows 程序，退出码原样透传
rwsl -d Ubuntu-24.04 -- /mnt/c/Windows/System32/cmd.exe /c "echo hi & exit 7"   # 输出 hi，退出码 7

# 管道、重定向、Linux 管道消费 Windows 输出都可用
rwsl -d Ubuntu-24.04 -- /bin/sh -c 'printf "a\nb\n" | /mnt/c/Windows/System32/findstr.exe b'

# 环境变量与 wsl.exe 相同：默认继承 Windows 环境，Linux 环境变量需通过 WSLENV 共享
rwsl -d Ubuntu-24.04 -- /usr/bin/env WSLENV=FOO FOO=bar /mnt/c/Windows/System32/cmd.exe /c "echo %FOO%"
```

**0.5 新增：交互式 tty 下的 ConPTY。** 当 Linux 侧标准输入/输出/错误是同一个 tty 且窗口尺寸非 0 时，guest 的 `binfmt_misc` 会置 `CreatePseudoconsole = true`，`rwsl` 现在会走微软的 ConPTY：`CreatePseudoConsole` 直接接在 stdin/stdout Hyper-V socket 上，子进程通过 `STARTUPINFOEXW` 的 `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE` 属性挂到伪控制台，control 通道里的 `LxInitMessageWindowSizeChanged` 转成 `ResizePseudoConsole`，退出时 `ClosePseudoConsole` 刷出剩余输出后再发退出码。交互式程序（如 `cmd.exe`、`powershell.exe`）的 VT 渲染输出（含颜色、光标、清屏和窗口标题）出现在终端流里，stdin 键入、窗口尺寸（`TIOCGWINSZ`）和运行中 resize 都生效。

如果宿主环境的 `CreatePseudoConsole` 不可用（例如在受限的进程树里调用会返回 `HRESULT 0x80070006`，见“已知限制”），`rwsl` 会打印一条警告并自动回退到 0.4 的管道中继，`.exe` 仍能正常运行。

```powershell
# Linux 侧在 tty 里启动 Windows 程序 → 自动进入 ConPTY 模式
rwsl -d Ubuntu-24.04 -- python3 -c "import pty,os; os.execvp('/mnt/c/Windows/System32/cmd.exe', ['cmd.exe','/c','echo hi & exit 5'])"
```

### 启动选择与强制关机（0.6 新增）

- `--distribution-id <GUID>`：直接按发行版 GUID 启动，不经过名称查询；接受 `{...}`、无花括号或 32 位十六进制写法。与 `wsl.exe` 的解析细节一致：`--distribution-id` 可以覆盖之前出现的 `-d`（后者会被清空），而已经选过发行版后再写 `-d` 会报 `Distribution name already set`；格式不合法的 GUID 在解析阶段报错；不存在的 GUID 由服务返回 `0x80040302`（distribution not found）。
- `--system`：在 WSLg 的隐藏系统发行版里运行默认 shell 或指定命令——`CreateLxProcess` 的 `Flags` 置 `LXSS_CREATE_INSTANCE_FLAGS_USE_SYSTEM_DISTRO (0x8)`，目标 GUID 仍照常由 `-d` / `--distribution-id` 解析并可同时传入（与 `wsl.exe` 一致，`--system` 生效时优先进入系统发行版）。默认用户是 `wslg`，可用 `-u root` 切到 root。
- `--shutdown --force`：把 `force` 透传给 COM `Shutdown(BOOL)`，强制结束仍在运行的交互进程后关闭 WSL 虚拟机；`--force` 单独出现会被当作无效选项拒绝。
- `--import-in-place <名称> <VHDX 文件>`：调用 vtable 槽位 24 `ImportDistributionInplace(name, vhdPath)`，把已有 ext4 VHD/VHDX 原地注册为新发行版（不复制磁盘），成功时打印 `Operation succeeded.` / `操作成功完成。`。

### 在线发行版列表（0.7 新增）

```powershell
rwsl -l -o            # 等价于 rwsl --list --online：列出可安装的发行版
```

- **数据来源**：默认从 `https://raw.githubusercontent.com/microsoft/WSL/master/distributions/DistributionInfo.json` 通过 WinINet（`InternetOpenW` + `InternetOpenUrlW` + `InternetReadFile`，系统代理配置自动生效，连接/发送/接收超时 20 秒）下载并解析；与 `wsl.exe` 使用同一网络栈和同一份 manifest。
- **输出格式**：与 `wsl.exe -l -o` 逐行一致——本地化标题两行、空行、`NAME` 与 `FRIENDLY NAME` 表头（名称列宽 = 最长名称与 `NAME` 取大者再 +4），以及 25 个可安装发行版；每个 `ModernDistributions` flavor 默认只显示前 4 个版本（如 `Ubuntu-20.04` 被省略），随后是 legacy `Distributions` 中未被同名条目覆盖的条目；条目按 manifest 顺序、按 `Name` 精确去重（首次出现者优先），并按当前进程架构过滤（x64 需 `Amd64Url` 非空 / legacy `Amd64: true`，arm64 对应 `Arm64Url` / `Arm64`）。
- **选项组合**（对照本机 WSL 3.0.1.0 实测）：`-l -o -q` 与 `-l -o --running` 中 `-q` / `--running` 被忽略，仍输出完整在线表并退出 0；`-l -o -v` 与 `-l -o --all` 打印完整帮助并以 -1 退出（与本机 `wsl.exe` 一致）；单独写 `-o` / `--online` 会被当作无效命令行参数拒绝。
- **注册表覆盖**：`HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Lxss\DistributionListUrl` 替换默认 manifest 地址，`DistributionListUrlAppend` 指定额外 manifest（其条目排在主列表之前并优先显示，同名去重）；两者都支持 `https://` 与 `file:///C:/path/to/file.json` 本地文件（UTF-8 / UTF-16 带 BOM 均可）。网络失败会给出可读错误（如 `Wsl/WININET_E_TIMEOUT: the operation timed out (WinINet error 12002)`）。
- **manifest 解析**：`rwsl-core::manifest` 是零依赖手写 JSON 解析器（保留对象键顺序，支持 `\uXXXX` 与代理对转义），只保留 `Name` / `FriendlyName` 与架构过滤所需的字段；附带 `merge_online_lists`（override 优先 + 去重）与 `file_url_to_path`。网络下载与注册表读取在 `rwsl-service::online` / `registry::distribution_list_urls`。

### 完整版本信息与选项解析对齐（0.8 新增）

- **`--version` / `-v` 完整 7 行**：输出 `rwsl <版本>` 后依次为 WSL、内核、WSLg、MSRDC、Direct3D、DXCore、Windows 版本，后 7 行与 `wsl.exe --version` 逐行一致。WSL 版本取自 `HKLM\…\Lxss\MSI\Version`（缺失时回退读取安装目录 `wsl.exe` 的文件版本），Windows 版本取自注册表 `CurrentVersion`；内核 / WSLg / MSRDC / Direct3D / DXCore 是 `WslClient.cpp` 里的编译期宏，没有 API 或注册表值，`rwsl` 从已安装的 `libwsl.dll`（回退 `wsl.exe`）只读数据段中的五字符串字面量块（顺序为 `DXCore → Direct3D → MSRDC → WSLg → Kernel`）中提取，并按各字符串结构校验；若未来 WSL 改变了布局则省略对应行（MSRDC 还会回退到 `msrdc.exe` 的文件版本，去掉末尾 `.0`），绝不猜测填充。
- **顶层 `-v` 是 `--version` 的别名**：与 `wsl.exe` 一致，`rwsl -v`、`rwsl -v -l`、`rwsl -d Ubuntu-24.04 -v` 都输出完整版本信息；只有 `--list` 之后的 `-v` / `--verbose` 才表示详细列表。
- **`--list` 之后的严格子解析**：`--list` 只接受列表修饰符（`--all`、`--running`、`-q|--quiet`、`-v|--verbose`、`-o|--online`），其余 token 报 `Invalid command line option`（如 `rwsl -l --status`、`rwsl -l --version` 被拒绝）；`--all` / `--running` / `-q` / `--quiet` / `--verbose` / `-o` / `--online` 不带 `--list` 单独出现也按无效选项拒绝，均与 `wsl.exe` 实测一致。顶层选项写在 `--list` 之前仍按原行为生效（如 `rwsl --status -l` 输出状态）。

### `rwslpath` 对齐与 `--manage -s`（0.9 新增）

- **`rwslpath` 路径转换按 WSL 测试集对齐**（对照 `microsoft/WSL/test/linux/unit_tests/wslpath.c`）：
  - 绝对 Windows 路径规范化 `.` / `..` 与重复分隔符：`C:\Windows\..\Users` → `/mnt/c/Users`，`C:\Foo\` → `/mnt/c/Foo/`；相对路径仍只转换分隔符（`relative\path` → `relative/path`，`foo\` → `foo/`）。
  - 支持扩展长度前缀 `\\?\C:\Users` → `/mnt/c/Users`；本机 `wslpath` 3.0.1.0 不接受 `\\?\UNC\wsl.localhost\...`（0.17 起按实机拒绝）。
  - `\\wsl.localhost\<distro>` / `\\wsl$\<distro>` 校验 distro 与当前发行版名一致（不区分大小写且要求前缀边界）：其他发行版、仅前缀相同的名称（如 `Ubuntu-24.04-other`）以及空的 distro 均报 `wslpath: <输入>`，不再静默映射到当前发行版。
  - WSL → Windows 保留尾部分隔符：`/mnt/c/Users/` → `C:\Users\`、`/proc/1/` → `\\wsl.localhost\Ubuntu-24.04\proc\1\`（盘符根 `/mnt/c/` 仍为 `C:\`，不会出现双斜杠）。
  - 采用 WSL 的 NTFS 转义约定：Linux 文件名中的 NTFS 非法 ASCII 字符映射到 `U+F000 + 字节`（`\` → `U+F05C`、`:` → `U+F03A`，以及 `* ? " < > |` 与控制字符）；Windows → WSL 时仅 `\\wsl.localhost` 路径做反转义，DrvFs 路径按 `wslpath` 语义保留转义拼写。
- **`--manage <发行版> -s <true|false>`**：补齐 `wsl.exe --help` 中 `--set-sparse, -s` 的短选项别名，可与 `--allow-unsafe` 任意顺序组合。

### 调试 shell 与命令行边界对齐（0.10 新增）

- **`rwsl --debug-shell`**：按 `WslClient.cpp::RunDebugShell()` 的流程实现——用当前进程令牌取用户 SID（`OpenProcessToken` + `GetTokenInformation(TokenUser)` + `ConvertSidToStringSidW`），打开 `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Lxss\DebugShell` 读取以 SID 为值名的命名管道路径，再 `CreateFileW` 以 `SECURITY_SQOS_PRESENT`（匿名 SQOS）连接；成功后先写一个 `\n`（agetty 需要 LF 才打印提示符），进入 `ConsoleGuard` 交互模式，独立线程把 stdin 中继到管道、主线程把管道中继到 stdout，断开时补一个换行并恢复控制台。与 `wsl.exe` 一致，`--debug-shell` 之后的参数全部忽略（`rwsl --debug-shell x`、`--debug-shell --help` 等都直接尝试连接），`--debug-shell=…` 形式按无效选项拒绝。非管理员时打印 `运行调试 shell 需要以管理员身份运行 rwsl.exe。` 到 stdout 并以 1 退出；`AllowDebugShell=0` 策略与 `DebugShell` 键缺失/访问被拒的原始错误码分别处理。
- **`-e` / `--exec` 边界**：`-e` / `--exec` 后面没有任何 token 时在解析阶段报错（对应 `wsl.exe` 的 `Wsl/E_INVALIDARG`）；`-e ""` 与 `wsl.exe` 一样无输出并退出 0；`-e "" x` 这种空命令名带参数的形式被拒绝（`Wsl/Service/E_INVALIDARG`）。
- **`--shell-type` 严格校验**：只接受精确小写 `none` / `standard` / `login`，`noprofile` 与任意大小写变体（`STANDARD`、`Login` 等）在解析阶段拒绝；`--shell-type none` 不带命令在连接服务前被拒绝；`--shell-type=…` 等号写法按无效选项拒绝（与 `wsl.exe` 实测一致）。

### `wslpath` / `--cd` 边界修正（0.17 新增）

按本机 `wsl.exe` 3.0.1.0 与真实 `wslpath` 实测补齐路径边界：

- **空路径**：`rwslpath ""`、`rwslpath -u ""`、`rwslpath -w ""`、`rwslpath -m ""` 输出 `.` 并退出 0（此前报 `wslpath:` 错误）；`-a ""` 仍按当前目录解析。
- **拒绝根相对与扩展 UNC**：`-u` 输入单个 `\foo` 或 `/mnt/c/...` 按真实 `wslpath` 报 `wslpath: <输入>` 并退出 1（不再按当前盘符拼成 `/mnt/<盘符>/...`）；`\\?\UNC\...` 同样被拒绝（普通 `\\wsl$\...` / `\\wsl.localhost\...` 与 `\\?\C:\...` 仍支持）。
- **相对 `-w` / `-m` 规范化**：`a//b` → `a\b`、`./x` → `x`、`a/../b` → `b`、`a/b/../` → `a\`、`a/b//` → `a\b\`；相对路径中的字面反斜杠按 NTFS 规则转义为 `U+F05C`（`a\b` → `a\uf05cb`）；`.`、`./` 与越过当前目录的 `../x` 按当前 Windows 目录对应的 WSL 路径解析。
- **`--cd` UNC 翻译失败回退**：`--cd \\wsl$\<其他已存在发行版>\...` 或 `--cd \\?\UNC\...` 在 Windows 侧路径存在但 `wslpath` 无法翻译时，打印 `wsl: Failed to translate '<路径>'` 后从所选用户的主目录启动并退出 0（`-u root` 对应 `/root`），与 `wsl.exe` 一致；不存在的发行版/目录仍报错。
- 已知限制不变：独立 `rwslpath` 不访问 guest，仍不跟随 Linux 符号链接（真实 `wslpath -w` / `-m` 会 `realpath(3)` 解析）。

### 列表/状态优先级与组合修正（0.16 新增）

按本机 `wsl.exe` 3.0.1.0 实测修正 `--status` / `--version` 与 `--list` 的组合边界：

- **`--status` / `--version` / `-v` 立即生效并忽略后续参数**：`rwsl --status --help`、`--status --version` 输出状态；`rwsl --version --help`、`-v --help` 输出版本信息；不再被后面的 `--help` 或 `--list` 覆盖（此前 `--status --help` 会打印帮助并退出 -1）。
- **`-l --running -v` 与 `wsl.exe` 一致忽略 `--running`**：请求详细表格时仍列出全部发行版（`-l -v --running` 同理）；`-l --running -q` 仍只输出正在运行的发行版名称。
- **quiet+verbose 组合按实机拒绝**：`-l -q -v`、`-l -qv`、`-l -vq`、`-l --running -qv` 等打印帮助并以 -1 退出（修正 0.11 按 master 源码写成接受 `-qv` 的偏差）。
- 新增 2 个单测覆盖状态/版本忽略尾随参数与 verbose 列表的 running 过滤边界（Windows 总计 96 个，Linux 76 个）。

### 空字符串选项值处理（0.15 新增）

本机 `wsl.exe`（3.0.1.0）把空字符串 argv token 当作合法值传给后续逻辑，而不是当成“缺少参数”。0.15 对齐：

- **选项解析接受空值**：`rwsl -d ""`、`rwsl -u ""`、`rwsl --cd ""`、`rwsl --set-default ""`、`rwsl --terminate ""`、`rwsl --unregister ""`、`rwsl --export "" out.tar` 等不再在解析阶段报 `Missing value for option`；只有选项后面确实没有下一个 token 时才报缺值。
- **空值交由对应逻辑报语义错误**：`-u ""` 返回 `the specified user does not exist inside the distribution`（与 `wsl.exe` 的 `WSL_E_USER_NOT_FOUND` 对应），**不会**回退到发行版默认用户；`-d ""` / `--set-default ""` / `--export "" …` 等服务层查询发行版失败并退出 1，不会改动任何发行版；`--cd ""` 报路径错误；`--shell-type ""` 与 `--distribution-id ""` 仍按各自校验拒绝；`--set-default-version ""` 按版本号解析拒绝。
- **仅有选项缺 token 才报错**：如 `rwsl -d`、`rwsl --user`、`rwsl --cd` 末尾没有值，仍按缺失参数拒绝。

### `--cd` Windows 路径校验与所选发行版上下文（0.14 新增）

对照 `WslClient.cpp::ChangeDirectory` 与本机 `wsl.exe` 3.0.1.0 实测：

- **Windows 路径前置校验**：`wsl.exe` 对不以 `/` 或 `~` 开头的 `--cd` 视为 Windows 路径，要求绝对路径（驱动器的 `X:\` / `X:/` 或 UNC 的 `\\…`），并调用 `SetCurrentDirectoryW` 检查目录存在；不存在报 `ERROR_PATH_NOT_FOUND`（系统找不到指定的路径），普通文件报 `ERROR_DIRECTORY`（目录名称无效），`C:Windows` 这类驱动器相对路径报 `E_INVALIDARG`。此前 `rwsl` 不校验就直接交给 guest，导致 Windows 路径不存在时 guest `chdir` 失败但 `rwsl` 仍以 0 退出；0.14 起在 Windows 侧先校验，失败时以 1 退出并给出清晰错误。
- **UNC 路径按实际所选发行版校验**：`--cd \\wsl.localhost\<发行版>\…` 的发行版名校验现在使用本次 `-d` / `--distribution-id` 选中的发行版（未指定时用默认发行版），而不是总是用默认发行版；其他发行版或仅前缀相同的名称仍被拒绝。（0.17 起与 `wsl.exe` 对齐：若 Windows 侧路径存在但翻译失败，则打印 `Failed to translate` 警告并以默认用户主目录启动、退出 0；不存在的发行版仍报错。）
- **保持原有行为**：Linux 路径（`/…` 与 `~…`）原样传给 guest，路径不存在时与 `wsl.exe` 一样记录 `chdir(...) failed` 并回退到 `/` 且退出 0；相对路径（`.`、`sub`）和驱动器相对路径（`C:Windows`）在客户端拒绝；`C:/Windows/`、`\\?\C:\Windows`、`\\wsl.localhost\Ubuntu-24.04\tmp` 可正常转换并在 guest 中进入对应目录。

### 单值动词尾随参数与版本号解析修正（0.13 新增）

0.11 曾按 `microsoft/WSL` `master` 源码给 `--set-default` / `--terminate` / `--unregister` / `--set-default-version` 加上尾随参数拒绝；但**本机实际安装的 `wsl.exe` 3.0.1.0 并不拒绝，而是读取第一个值后静默忽略后续所有参数**。0.13 按实测行为修正：

- **单值动词忽略尾随参数**：`--set-default` / `-s` / `--setdefault`、`--terminate` / `-t`、`--unregister`、`--set-default-version` 都只消费第一个值，后面的 token（包括选项）全部忽略。验证：`wsl.exe --set-default Ubuntu-24.04 extra`、`--terminate Ubuntu-24.04 extra`、`--set-default-version 2 extra` 都退出 0 并执行动作。**注意**：因此 `--unregister <发行版> extra` 会真的注销 `<发行版>` 并忽略 `extra`，使用时不要多写参数。
- **`--set-version` 取前两个参数**：`--set-version <发行版> <版本> [多余参数…]` 的多余 token 被忽略（`wsl.exe --set-version Ubuntu-24.04 3 extra` 与不带 `extra` 一样在发行版查询后报告“无法解析版本号”）。
- **版本号前缀解析**：`--set-default-version` / `--import --version` / `--set-version` 与 `wsl.exe` 一样接受十进制数字前缀：`02`、`2x` 都解析为 `2`；`0x2` / `abc` / `3` 无效。
- **`--export --format` 区分大小写**：只接受小写 `tar` / `tar.gz` / `tar.xz` / `vhd`；`--format TAR` 等大写写法被拒绝（实测 `wsl.exe` 报“参数错误”）。
- **`--unmount` 合并剩余参数**：与 `WslClient.cpp::Unmount` 直接把剩余命令行作为磁盘路径一致，`--unmount a b` 的磁盘路径按 `"a b"` 传递，不再报“参数过多”；`--unmount --vhd` 也会把 `--vhd` 当磁盘名传给服务层。

### 帮助、隐藏选项与边界补全（0.12 新增）

对照本机 `wsl.exe`（3.0.1.0）实测与 `src/windows/common/WslClient.cpp`：

- **`--help` 只接受长选项并忽略尾随参数**：`rwsl --help` 打印帮助后以 `-1` 退出（与 `wsl.exe` 的 4294967295 / -1 一致）；`--help x`、`--help --bad` 等尾随内容全部忽略。`-h` / `-?` 不再作为帮助别名，按无效选项拒绝；`/?` 不是选项，按 Linux 命令原样传给发行版（与 `wsl.exe` 一致）。
- **隐藏选项 `--parent-console <pid>`**：解析正整数进程 ID，在执行任何动作前调用 `FreeConsole()` + `AttachConsole(pid)` 附加到指定父进程的控制台（与 `WslClient.cpp` 相同）；缺少参数、非数字参数或 `--parent-console=…` 在解析阶段拒绝，附加失败返回可读 Win32 错误并以 1 退出。该选项不出现在帮助里，与 `wsl.exe` 一致。
- **`--` 结束符**：`rwsl -l --`、`rwsl --shutdown --` 被接受；`--` 之后再出现参数按无效选项拒绝（如 `rwsl -l -- -q`、`rwsl --shutdown -- x`）。`--status` / `--version` 仍与 `wsl.exe` 一样忽略尾随参数。
- **移除 `--mount -b`**：`wsl.h` 虽定义了 `WSL_MOUNT_ARG_BARE_OPTION 'b'`，但 `Mount()` 的 `ArgumentParser` 并未注册它，本机 `wsl.exe --mount x -b` 实测报无效参数；`rwsl` 只接受 `--bare`，保留真正注册的 `-n` / `-t` / `-o` / `-p`。
- **安装类动词统一提示未实现**：`--uninstall` 也归入未实现动词（不会执行任何卸载操作）；`--install` / `--update` / `--uninstall` 会吞掉其后的选项和位置参数（如 `--install Ubuntu --web-download`、`--update --pre-release`、`--uninstall Ubuntu`），统一打印“未实现，请用系统 wsl.exe”的提示，而不是报无关选项错误。

### 命令行解析严格对齐（0.11 新增）

对照 `microsoft/WSL` 的 `src/windows/inc/wsl.h` 与 `src/shared/inc/CommandLine.h`（`ArgumentParser`），补齐并收紧以下解析规则：

- **拒绝所有 `--option=value` 等号写法**：WSL 的参数解析器只匹配独立的选项 token，值必须是下一个参数；`--distribution=…`、`--user=…`、`--cd=…`、`--shell-type=…`、`--format=…`、`--version=…`、`--set-sparse=…`、`--move=…`、`--set-default-user=…`、`--resize=…`、`--set-default=…`、`--terminate=…`、`--unregister=…`、`--set-default-version=…`、`--name=…`、`--type=…`、`--options=…`、`--partition=…`、`--shutdown=…` 以及 `--distribution-id=…`、`--debug-shell=…` 全部按无效选项拒绝。此前 `rwsl` 对其中一部分接受等号写法，与 `wsl.exe` 不一致。
- **`--shutdown` 只接受 `--force`**：`--shutdown` 之后的 token 必须全部是 `--force`（可重复），任何位置参数或其他选项（如 `--shutdown --force x`、`--shutdown -d Ubuntu`、`--shutdown --help`）都被拒绝；`--force` 必须写在 `--shutdown` 之后，单独出现或写在前面（`--force --shutdown`）按无效顶层选项拒绝。
- **带单个值的顶层动词**：`-s|--set-default`、`-t|--terminate`、`--unregister`、`--set-default-version` 补上取值解析，并新增 `--set-default` 的旧别名 `--setdefault`。（0.11 曾按 `master` 源码拒绝尾随参数；0.13 按本机 `wsl.exe` 3.0.1.0 实测改为忽略尾随参数，见 0.13 小节。）
- **`--list` 组合短选项**：`-l -qv`、`--list -qvo` 这类由 `q` / `v` / `o` 组成的短选项簇按 `ArgumentParser` 的逐字符规则展开；`--list` 子解析器不再接受第二个 `-l` / `--list`（`-l -l` 被拒绝），`-qx` 等含未知字符的组合被拒绝。（本机 `wsl.exe` 3.0.1.0 实测 quiet+verbose 组合打印帮助并退出 -1，0.16 已按实机修正。）
- **`--manage` 短别名**：补上 `wsl.h` 中定义的 `-m`（`--move`）与 `-r`（`--resize`），与已有的 `-s`（`--set-sparse`）一致；`--mount` 的 `-n` / `-t` / `-o` / `-p` 短别名继续保留（同出自 `wsl.h`，虽然 `wsl.exe --help` 未列出；0.12 起按实测移除 `-b`，只接受 `--bare`）。

`rwsl --help` / `rwslpath -h` 可查看完整说明。`--install`、`--update`、`--uninstall`、`--web-download`、`--no-launch`、`--enable-wsl1`、`--fixed-vhd` 等较重的安装类动词暂未实现，会明确提示改用系统 `wsl.exe`。

`rwslpath` 与 `wslpath` 行为一致：

```powershell
rwslpath 'C:\Users\Administrator'            # → /mnt/c/Users/Administrator
rwslpath -w '/home/me'                       # → \\wsl.localhost\Ubuntu-24.04\home\me
rwslpath -m '/mnt/d/a b'                     # → D:/a b
rwslpath -a 'relative\path'                  # 先按当前目录补全再转换
```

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

`CreateLxProcess` 的参数与 `wsl.exe` 相同：UTF-8 的 argv、UTF-16 的工作目录与环境块、`%PATH%` 展开、标准句柄类型（控制台句柄 → `LxssHandleConsole`，管道/文件 → `LxssHandleInput` / `LxssHandleOutput` + 句柄值）。

`Flags` 参数是服务的 `LXSS_CREATE_INSTANCE_FLAGS_*` 位域，**不是** `wsl.exe` 客户端的 `LXSS_LAUNCH_FLAG_*`（`svccomm.cpp` 会先做转换）。`rwsl` 固定传 `ALLOW_FS_UPGRADE (0x1)`，交互式默认 shell / `--shell-type login` 时加 `SHELL_LOGIN (0x10)`（此时 Filename 必须为空），`--system` 时加 `USE_SYSTEM_DISTRO (0x8)`。各位的取值已在 WSL 3.0.1.0 上逐一实测确认：`0x2` = `OPEN_EXISTING`（发行版未运行时返回 `E_NOT_SET`）、`0x4` = `IGNORE_CLIENT`、`0x8` = `USE_SYSTEM_DISTRO`、`0x10` = `SHELL_LOGIN`（带 Filename 时返回 `E_INVALIDARG`）。另外调用前必须先 `WSAStartup(2.2)`，否则 RPC 在接收服务返回的 socket 句柄时会以 `WSANOTINITIALISED (0x8007276D)` 失败。

- **WSL 2**：服务不返回进程句柄，而是返回 5 个 socket —— `stdin`、`stdout`、`stderr`、`control`、`interop`。`rwsl` 起线程做双向中继；`control` 通道保持打开并转发终端尺寸变化（`LxInitMessageWindowSizeChanged`，20 字节）；主线程按 `MESSAGE_HEADER` 帧读取 `interop` 通道，收到 `LxInitMessageExitStatus`（type 9）后把消息原样回发作为确认，并返回其中的退出码；收到 `LxInitMessageCreateProcessUtilityVm`（type 8，Windows 互操作请求）则交给后台线程处理（见第 6 节）。
- **WSL 1**：服务返回的是 LX 进程句柄，不适用 `WaitForSingleObject`（会永久阻塞）。`rwsl` 与 `wsl.exe` 的 `LxBusClientWaitForLxProcess` 一样，对该句柄发 `DeviceIoControl(0x2200D3)`（`LXBUS_IPC_LX_PROCESS_IOCTL_WAIT_FOR_TERMINATION`，4 字节入出联合体：输入超时 `INFINITE`，输出等待状态），再按 `WIFEXITED` 规则解码退出码。

### 3. 终端（`crates/rwsl-service/src/console.rs`）

进入时保存 `CONIN$` / `CONOUT$` 的模式与代码页并切到 UTF-8：输入开启窗口事件与 VT 输入、关闭回显 / 行输入 / 处理输入；输出开启 VT 处理与 `DISABLE_NEWLINE_AUTO_RETURN`（不支持则回退）。退出时全部恢复，对应 WSL 的 `ConsoleState.cpp`。

### 4. `rwsl-core`（跨平台，纯 Rust，可在任何系统上跑测试）

- `wslpath`：Windows ↔ WSL 路径转换，含 `\\wsl$\` / `\\wsl.localhost\`（distro 名校验）、`\\?\C:` 扩展前缀（`\\?\UNC\…` 与根相对 `\foo` / `/foo` 按 `wslpath` 3.0.1.0 拒绝）、`/mnt/<盘符>`、`.`/`..` 归一化、尾部分隔符保留、NTFS 非法字符 `U+F000..U+F07F` 转义/反转义与相对路径规则，对齐 `microsoft/WSL` 的 `wslpath` 单元测试集；
- `guid`：Win32 `GUID` 内存布局与文本互转，及 `CLSID_/IID_` 常量；
- `distro`：`LxssDistributionState`、`LXSS_DISTRO_FLAGS_*` 与列表标签；
- `config`：`.wslconfig`（`[wsl2]`、`[experimental]`…）与 `/etc/wsl.conf`（`[boot]`、`[automount]`、`[network]`、`[interop]`、`[user]`）解析；
- `size`：`8GB` / `512MB` 之类的大小解析与格式化；
- `manifest`：WSL 发行版清单（`DistributionInfo.json`）解析、按架构过滤、每 flavor 前 4 条限制、与 override 清单合并去重及 `file://` URL 转本地路径；
- `versions`：在 PE 镜像字节中定位 WSL 内嵌的 `DXCore → Direct3D → MSRDC → WSLg → Kernel` 版本字符串块，带结构校验与单测。

### 5. 发行版管理（`crates/rwsl-service/src/transfer.rs`）

`ILxssUserSession` 的其余 vtable 槽位对应 WSL 的管理能力：`SetVersion`(17)、`ExportDistribution`(18) / `ExportDistributionPipe`(19)、`AttachDisk`(20)、`DetachDisk`(21)、`MountDisk`(22)、`Shutdown`(23)、`ImportDistributionInplace`(24)、`MoveDistribution`(25)、`CompactDistribution`(26)、`ResizeDistribution`(12)、`SetSparse`(14)、`RegisterDistributionPipe`(5)。

- **导出 / 导入**：`ExportDistribution` / `ImportDistribution` 需要传入一个**真实文件句柄**（或管道句柄），服务直接往里面写 tar/VHD 流，因此 `--export` 先创建目标文件或用 `GetStdHandle` 拿 stdout 管道，`--import ... -` 从 stdin 管道读；gzip / xz 压缩由服务端按 flags（`EXPORT_FLAG_GZIP=2`、`XZIP=4`）完成。
- **stderr 中继**：`resize` / `compact` / `export` 等长操作会由服务往 stderr 句柄写进度（如 `e2fsck`、`resize2fs` 输出）。`rwsl` 用 `CreatePipe` 造一条匿名管道，把写端作为 `system_handle` 传给服务，后台线程把读端内容实时转发到本进程 stderr，调用结束后关闭写端并 join 线程。
- **`--set-default-user`**：先用 `rwsl -d <distro> -u root -- /usr/bin/id -u <user>` 取到 uid，再调 `ConfigureDistribution(uid, LXSS_DISTRO_FLAGS_UNCHANGED)` 写回。
- **`--set-sparse`**：非稀疏磁盘上设 `true` 会被服务以 `0x80070057` 拒绝（与 `wsl.exe` 相同），`--allow-unsafe` 对应 `allow_unsafe` 标志；改回 `false` 前必须先 `--shutdown`，否则服务报共享冲突 `0x80070020`。
- **`--resize`**：参数在 CLI 层解析为字节数（支持 `2TB`、`512MB` 等写法），服务会依次跑 `e2fsck` / `resize2fs`；要求发行版完全停止（仅 Stopped 但 VM 未关时服务返回 `0x8004030C`，与 `wsl.exe` 一致）。
- **`--mount` / `--unmount`**：流程与 `WslClient.cpp` 的 `Mount()` / `Unmount()` 一致。`--mount` 先把磁盘附加到 WSL 2 虚拟机（`AttachDisk`，`--vhd` 用 `LXSS_ATTACH_MOUNT_FLAGS_VHD` 并把路径规范成绝对路径，否则用 `PASS_THROUGH`）；非 `--bare` 时再对同一路径调 `MountDisk(Disk, Flags, PartitionIndex, Name, Type, Options)`，服务返回的 `MountName`（`CoTaskMem` 字符串）就是 `/mnt/wsl/` 下的目录名。`--vhd` 时若错误为"已附加"（`0x80040312` / `0x80040318`）会忽略并继续挂载其它分区，与 `wsl.exe` 一致。`--unmount` 调 `DetachDisk`，遇到 `ERROR_FILE_NOT_FOUND`（`0x80070002`）会用绝对路径重试一次；`Result` 非 0 时按负的 Linux errno 打印失败信息。
- **`--import-in-place`**：直接调用槽位 24 的 `ImportDistributionInplace(LPCWSTR DistributionName, LPCWSTR VhdPath, LXSS_ERROR_INFO*, GUID* pDistroGuid)`（`com.rs::import_distribution_inplace`），没有文件句柄和管道要封送，参数与 `wslservice.idl` 一一对应；服务端对 VHDX 格式/路径的校验错误会原样解码返回（非 VHDX 文件 → `0x80070057` `E_INVALIDARG`，对应 `wsl.exe` 的 `Wsl/Service/RegisterDistro/E_INVALIDARG`；路径不存在 → `0x80070003`）。

### 6. Windows 互操作（`crates/rwsl-service/src/interop.rs`）

在 WSL 2 里执行 `.exe` 时，guest 的 `binfmt_misc`（`src/linux/init/binfmt.cpp`）会打开一个 vsock 监听端口，并通过会话的 interop 通道发来 `LxInitMessageCreateProcessUtilityVm`（type 8）消息。`rwsl` 的实现在语义上对应 `src/windows/common/interop.cpp` 的 `CreateProcessVmMode`：

1. **解析消息**：`MESSAGE_HEADER`(16) + `Port`(4) + `LX_INIT_CREATE_NT_PROCESS_COMMON`；注意 `FilenameOffset` 等偏移是相对 `Common` 起始位置（而不是相对消息头或 `Buffer`）的，字符串区从 `Common.Buffer`（`Common` 偏移 25）开始。取到 UTF-8 的 Windows 程序路径、工作目录、参数列表（`CommandLineCount` 个 NUL 分隔串）和环境变量增量（`K=V\0…\0\0`）。
2. **连接 4 条 Hyper-V socket**：`WSASocketW(AF_HYPERV, SOCK_STREAM, HV_PROTOCOL_RAW)` → 绑定通配地址 → 连接到 `VmId = CreateLxProcess 返回的 InstanceId`、`ServiceId = HV_GUID_VSOCK_TEMPLATE` 且 `Data1 = Port`，依次是 stdin、stdout、stderr、control 四条连接。
3. **两种启动方式**：
   - **管道模式**（非 tty：管道、重定向、非交互命令）：用匿名管道作子进程的标准句柄，三个线程在管道与 socket 之间搬运数据；Windows 输出写完即 `shutdown(SD_SEND)`，保证 Linux 侧管道能读到 EOF。
   - **ConPTY 模式**（`CreatePseudoconsole = true`，即 Linux 侧的 stdin/stdout/stderr 是同一个 tty 且行列非 0）：把 stdin、stdout 两条 socket 标成可继承后直接交给 `CreatePseudoConsole(size, hInput, hOutput, 0, &hPC)`；起子进程时用 `STARTUPINFOEXW` + `InitializeProcThreadAttributeList`/`UpdateProcThreadAttribute(PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE)`，并以 `EXTENDED_STARTUPINFO_PRESENT` 调 `CreateProcessW`。子进程的 `STARTUPINFO.dwFlags` 设为 `STARTF_USESTDHANDLES`（句柄全为 NULL）——Windows 11 25H2（build 26200）上若不设该标志，当 `rwsl.exe` 自身的 stdout 被重定向到文件时，子进程会继承宿主的文件句柄而不是伪控制台句柄，导致普通 `echo` 绕过 ConPTY 直接写到 `rwsl` 的 stdout（最小 C 复现见第 5 节测试记录）。control socket 由后台线程按 20 字节 `LxInitMessageWindowSizeChanged` 帧读取，解析 `(Rows, Columns)` 后调 `ResizePseudoConsole`；进程退出时先 `ClosePseudoConsole` 把挂起输出刷进 stdout socket，再发退出状态。
   - `CreatePseudoConsole` 失败（如 `0x80070006`）时清除 socket 的继承标记、打印 `rwsl: 警告: …; falling back to pipe mode` 并回退到管道模式，而不是像 `wsl.exe` 那样让 guest 一直等待。
4. **创建进程**：命令行按 MS C 运行时规则加引号；环境块沿用 `BuildEnvironment` 的做法（当前 Windows 环境为底，叠加 Linux 传来的增量，大小写不敏感，空值表示删除，按大写键排序）；失败时把 `ERROR_FILE_NOT_FOUND` / `ERROR_ELEVATION_REQUIRED` / 其它映射成 `-ENOENT` / `-EACCES` / `-EINVAL` 填进响应。GUI 子系统的 PE 镜像会带上 `LX_INIT_CREATE_PROCESS_RESULT_FLAG_GUI_APPLICATION`。
5. **响应与退出码**：在 control socket 上发送 `LX_INIT_CREATE_PROCESS_RESPONSE`（40 字节，含 GUI 标志——通过读取 PE 头的 `Subsystem` 字段判断），等子进程退出（`WaitForSingleObject` + `GetExitCodeProcess`）后发送 `LX_INIT_PROCESS_EXIT_STATUS`（20 字节）。主线程继续等待 Linux 进程的退出状态；Linux 进程的退出码就是 Windows 进程的退出码。

交互式终端下 guest 会置 `CreatePseudoconsole = true` 时，`rwsl` 走 ConPTY；非 tty 的命令、管道和重定向走管道中继。两条路径的输出格式不同：ConPTY 下终端流是 VT 渲染序列（含清屏、光标和标题转义），Windows 侧程序看到的是真实控制台（`[Console]::WindowWidth/Height` 与 `TIOCGWINSZ` 一致，resize 会实时转发）。

### 7. 在线发行版列表（`crates/rwsl-service/src/online.rs`）

`--list --online` 不需要连接 COM 服务：先从 `HKLM\…\Lxss` 读取 `DistributionListUrl` / `DistributionListUrlAppend`，解析出主 manifest 与可选的 append manifest 地址（缺省用微软官方 URL）；`file://` 由 `rwsl_core::manifest::file_url_to_path` 转成本地路径后 `std::fs::read`，`http(s)://` 则通过 WinINet 下载（`InternetOpenW` 预配置代理，`InternetOpenUrlW(RELOAD | NO_UI | NO_CACHE_WRITE)`，循环 `InternetReadFile` 读取，8 MB 上限）；字节流支持 UTF-8 / UTF-16 BOM 解码后交给 `parse_manifest`，最后 `merge_online_lists(override, main, all)` 生成去重后的列表。CLI 的 `cmd_list` 在 `--online` 分支套用 `wsl.exe` 的组合校验与列宽规则输出表格。

### 8. 版本信息（`crates/rwsl-service/src/version.rs`）

`cmd_version` 先打印 `rwsl <版本>`，再调用 `version::wsl_versions()` 组装 7 行信息：安装目录由 `HKLM\…\Lxss\MSI\InstallLocation` 解析（缺失时回退 `%ProgramFiles%\WSL`）；WSL 版本取 `MSI\Version` 或 `wsl.exe` 的 PE 文件版本；其余五行由 `rwsl_core::versions::parse_embedded_versions` 扫描 `libwsl.dll`（回退 `wsl.exe`）得到——该函数按“可打印 ASCII NUL 结尾字符串、相邻间隔不超过 16 个零字节”的顺序维护 5 项滑动窗口，并用正则式的结构判断（DXCore：`10.x.x.x-日期-时间.ge-release`；Direct3D：三段数字-数字；MSRDC / WSLg：三段数字；内核：四段数字-后缀）识别版本块；MSRDC 另有 `msrdc.exe` 文件版本回退。

### 9. 调试 shell（`crates/rwsl-service/src/debug_shell.rs`）

`--debug-shell` 不经过 `ILxssUserSession`，而是连接 WSL 服务为当前用户创建的命名管道：SID 取自进程令牌，管道名取自 `HKLM\…\Lxss\DebugShell\<SID>`；`registry.rs` 为此提供保留原始错误码的 `debug_shell_pipe_name()`（区分键缺失、访问拒绝）与读取 `HKLM\SOFTWARE\Policies\Microsoft\Windows\WSL\AllowDebugShell` 的 `debug_shell_policy_allowed()`。连接后复用 `ConsoleGuard` 与 `handle.rs` 的阻塞读写做双向中继。

## 工程结构

```
rwsl/
├── Cargo.toml                 # workspace（release: LTO、strip、opt-level="s"、panic=abort）
├── crates/
│   ├── rwsl-core/             # 跨平台：wslpath / guid / distro / config / size / manifest / versions
│   ├── rwsl-service/          # Windows：COM 客户端、注册表、控制台、进程启动与中继、发行版管理（transfer.rs）、Windows 互操作（interop.rs）、在线列表（online.rs）、版本信息（version.rs）
│   └── rwsl-cli/              # 两个可执行文件：rwsl 与 rwslpath（手写参数解析）
├── tests/
│   └── interop_e2e.py         # 真机 Windows 互操作 pipe + ConPTY 端到端回归脚本
└── .github/workflows/         # ci.yml（测试 + clippy + 构建）与 release.yml（打 tag 自动发版）
```

## 测试

```powershell
cargo test --workspace          # 共 97 个单元测试（Linux 上跑 rwsl-cli 38 + rwsl-core 39 共 77 个；Windows 上另含 rwsl-service 的 20 个，含 2 个调试 shell 令牌/SID 测试、2 个在线 manifest 测试、2 个版本信息测试、5 个互操作消息解析/命令行格式化/环境合并/窗口尺寸消息测试）
cargo clippy --workspace --all-targets -- -D warnings
```

- 在 Linux 上也能跑 `cargo test -p rwsl-core -p rwsl-cli`（不含 Windows 专用模块）；
- `cargo check --workspace --target x86_64-pc-windows-gnu` 可对 Windows 专用代码做类型检查。

Windows 互操作的真机端到端回归脚本是 `tests/interop_e2e.py`（不参与 cargo 单元测试，需要本机 WSL 2 发行版）；它从 WSL 内触发 `.exe`，分别覆盖 pipe 模式（退出码、stdout/stderr 分离、stdin、Linux 管道、WSLENV 共享与 `/p` 路径翻译、未共享变量隔离）与 ConPTY 模式（退出码、VT 输出、stdout/stderr 合流、交互式 stdin、运行中窗口 resize、WSLENV 共享与 `/p` 路径翻译）。ConPTY 模式用 `pywinpty` 创建外层伪控制台，**必须在普通桌面上下文运行**；受限进程树里 `CreatePseudoConsole` 失败时脚本会检测到 `falling back to pipe mode` 并明确报错。

```powershell
pip install pywinpty                       # 仅测试依赖，不是 rwsl 的运行时依赖
python tests/interop_e2e.py --rwsl rwsl.exe --distro Ubuntu-24.04
python tests/interop_e2e.py --mode pipe --impl both    # rwsl.exe 与 wsl.exe 逐项对照
python tests/interop_e2e.py --mode conpty --rwsl target\debug\rwsl.exe
```

## 发布验收摘要（0.22.0）

0.22.0 是本轮真机对齐的发布验收版：运行时代码与 0.21.0 相同，补充了验收汇总并重新走完 CI/Release 流程。对照环境为 Windows 11 25H2（build 26200）+ WSL 3.0.1.0，主要验收项如下：

| 项目 | 结果 | 说明 |
|---|---|---|
| T1 列表与状态 | 通过 | `--status` / `--version` / `-v` 立即生效；`-l --running -v` 显示完整详细表；quiet+verbose 打印帮助并退出 -1 |
| T2 `rwslpath` 与 `--cd` | 通过 | 空输入、根相对路径、扩展 UNC、相对路径规范化与字面反斜杠转义对齐；`--cd` UNC 翻译失败时警告并回退主目录 |
| T3 `--import-in-place` 成功路径 | 人工待验 | 错误路径真机通过；系统安全策略禁止磁盘分区/格式化，无法自动创建小型 ext4 VHDX，成功注册路径未验证（见“已知限制”） |
| T4 `--export/--import --vhd` | 通过 | 关闭发行版后导出 5,608,833,024 字节 VHDX、隔离导入启动注销成功；运行中导出返回 `ERROR_SHARING_VIOLATION` / `0x80070020` 且不留半成品 |
| T5 `--system` 交互式 shell | 通过 | ConPTY 下默认用户 `wslg`、`-u root`、登录 bash、24×100 尺寸、退出码 17/23 透传均与 `wsl.exe` 一致 |
| T6 互操作端到端回归 | 通过 | `tests/interop_e2e.py`：pipe 模式 `rwsl` 与 `wsl.exe` 各 5/5；普通桌面 `--mode all` 下 `rwsl` 10/10（pipe 5 + ConPTY 5） |
| T7 CLI 帮助与参数边界 | 通过 | 已实现/未实现动词的帮助、缺参、尾随参数行为对齐；解析错误流与部分前置校验顺序差异记入已知限制 |
| T8 发布验收 | 通过 | 97 项单元测试、clippy `-D warnings`、Windows 构建与 GitHub Release 工作流成功；Release 资产包含 `rwsl.exe`、`rwslpath.exe`、README 与 LICENSE |

验收结论：`rwsl` 的已实现用户态命令、路径转换、发行版管理、VHD 导入导出、交互式 `--system` 与 Windows 互操作路径均已在真机通过验证；唯一未完成的 T3 成功路径依赖人工准备小型 ext4 VHDX。

## 已知限制

- 尚未实现：`--install` / `--update` / `--uninstall` / `--web-download` / `--no-launch` / `--enable-wsl1` / `--fixed-vhd`；
- `--debug-shell`：非管理员时的管理员提示路径已真机对照；成功连接调试管道后的交互中继需要管理员权限且 WSL 调试 shell 正在运行，本机以普通权限运行，未做真机端到端验证（管道路径读取、令牌 SID/提权判断由单元测试与错误路径覆盖）；
- `--version`：WSL 3.0.1.0 上 7 行版本信息与 `wsl.exe --version` 完全对齐；其中内核 / WSLg / Direct3D / DXCore 依赖扫描 `libwsl.dll`（回退 `wsl.exe`）里编译期字面量块的固定相对顺序，若未来 WSL 更换编译器布局导致匹配失败，这四行会被省略（不猜测填充）；MSRDC 还会回退 `msrdc.exe` 文件版本。仅在 WSL 3.0.1.0（x64）上真机验证；
- `rwslpath` 是独立的 Windows 可执行文件，不访问 guest 文件系统，因此只做文本路径翻译，不跟随 Linux 符号链接（真实 `wslpath -w` / `-m` 会调用 `realpath(3)`）；路径规范化、扩展前缀、distro 校验与 NTFS 转义按 `microsoft/WSL/test/linux/unit_tests/wslpath.c` 的用例对齐并由单元测试覆盖。
- `--import-in-place` 的 COM 调用与错误路径已真机验证，但成功注册真实 ext4 VHDX 的端到端路径未在本机验证（本机现有发行版的 VHDX 为 39 GB / 61 GB，不适合复制做测试盘；未新建测试用 ext4 磁盘）；
- `--system` 的命令模式与交互式默认 shell（默认用户 `wslg`、`-u root`、退出码透传与窗口尺寸）均已在 ConPTY 下真机验证；系统发行版内全屏 TUI 程序（如 `vim`）和中文输入法交互未做真机测试；
- `--export --vhd` 与 `--import --vhd` 已在本机真机端到端验证：关闭发行版（必要时 `wsl --shutdown`）后用 `rwsl --export Ubuntu-24.04 out.vhdx --vhd` 导出 5,608,833,024 字节 VHDX（文件头 `vhdxfile`，与 `wsl.exe --export --vhd` 输出等长），再用 `rwsl --import <名称> <目录> out.vhdx --vhd` 导入隔离发行版、启动执行命令并注销成功；发行版运行中导出时服务端返回 `0x80070020`（`ERROR_SHARING_VIOLATION`，对应 `wsl.exe` 的 `Wsl/Service/ERROR_SHARING_VIOLATION`；`rwsl` 退出 1，`wsl.exe` 退出 -1），且失败时不会留下半成品文件；
- `--list --online`：默认 HTTPS manifest 已真机验证；`DistributionListUrl` / `DistributionListUrlAppend` 的 `file://` 与去重逻辑由单元测试覆盖，但向 `HKLM\…\Lxss` 写入真实覆盖值的端到端路径未在本机验证（需要管理员权限，本机未改动机器级注册表）；manifest 按当前进程架构过滤（x64 真机验证，arm64 分支仅单测）；本机 `wsl.exe` 3.0.1.0 拒绝 `--list --online --all`，`rwsl` 的 CLI 按实测同样拒绝（解析/合并层保留了 all 参数）；在线列表需要网络连接；
- Windows 互操作的 ConPTY 路径需要宿主进程能调用 `CreatePseudoConsole`：在本机用 agent 工具链启动的受限进程树里，该 API（含最小原生 C 程序和系统自带的 `wsl.exe`）一律返回 `HRESULT 0x80070006`（`ERROR_INVALID_HANDLE`），只有 `explorer.exe` 启动的普通桌面进程里才成功；`rwsl` 遇到失败会自动回退到管道中继并打印警告。ConPTY 以 `flags = 0` 创建（不带 `PSEUDOCONSOLE_INHERIT_CURSOR`，避免向无应答的 Linux tty 发光标位置查询）；全屏 TUI 程序（`vim` 等）和中文输入法交互未做真机测试；
- `ILxssUserSession` 是微软的内部接口，跨 WSL 版本可能变化；本项目按 WSL 3.x（MSI / Store 版）的 IDL 实现，服务端仍是已安装的 WSL，因此只应与它自带的客户端版本配套使用；
- 已在 Windows 11 25H2（build 26200）+ WSL 3.0.1.0 上对照 `wsl.exe` 与 `wslpath` 真机验证：`-l` / `-l -v` / `-l --running` / `-l -q`（含中文系统下的标题、默认项后缀与英文状态列）、停止状态的发行版首次启动、stdin 管道、stdout/stderr 分离、退出码透传、`--cd` Windows 路径、`-u root` / 不存在的用户报错、`-t` / `--shutdown`、`rwslpath -a -u` / `-w`；
- 0.2.0 新增管理动词在同一环境真机验证：用自制的 ~4 MB 精简 rootfs 导入两个发行版，`--export` 的 tar 与 `wsl.exe --export` 结果 SHA-256 完全一致（75 个条目逐条一致）；`--export` 到 stdout 管道、`--import` 从 stdin 管道、`--format tar.gz` 导出并导入、`--set-version` 1↔2 往返（WSL 1 下进程正常退出且退出码正确透传）、`--set-default-user`（成功与不存在用户报错）、`--move`（注册表 BasePath 更新且可运行）、`--resize 2TB`、`--compact`、`--set-sparse true/false`（含 `--allow-unsafe` 与共享冲突、非稀疏盘拒绝等与 `wsl.exe` 一致的错误码）全部通过；WSL 1 下原 `WaitForSingleObject` 挂起问题改用 lxbus IOCTL 后修复。其他 WSL 版本未测试。
- 0.3.0 新增的 `--mount` / `--unmount` 在同一环境真机验证：用一个带 ext4 的 96 MB VHDX 测试，`rwsl --mount <vhdx> --vhd` 成功挂载为 `/mnt/wsl/DWSLrwslmounttestvhdx`（挂载名与 `wsl.exe` 完全一致），在 Ubuntu 内可读写该分区内容；`--name`、`--options ro`（`/proc/mounts` 显示 `ro`，写入被拒）、`--partition 0`、`--bare`（仅附加为块设备，不产生挂载点）、相对路径自动转绝对路径全部通过；`--partition 1`（ENOENT → `Linux error 2`）、`--type bogus`（ENODEV → `Linux error 19`）的退出码与错误号与 `wsl.exe` 一致；`--unmount <vhdx>`（含相对路径与 `ERROR_FILE_NOT_FOUND` 重试）与 `--unmount`（全部卸载）均成功，挂载目录被移除；不存在文件、非管理员挂载 `\\.\PhysicalDrive99`（`0x80040315`）的报错与 `wsl.exe` 对应。物理磁盘的真实挂载（非 VHD）因需要管理员权限未在本机验证。
- 0.4.0 新增的 Windows 互操作在同一环境真机验证（全部经 `rwsl -d Ubuntu-24.04 -- …` 触发 guest 的 `binfmt_misc`）：`cmd.exe /c "echo interop-ok & exit 7"` 输出 `interop-ok` 且退出码 7 透传；退出码 0 / 5 / 42 / 255 全部原样返回；stdout 与 stderr 分离正确；Linux 管道向 `findstr.exe` 提供 stdin 正常；`cmd.exe /c "dir C:\Windows\System32"` 经 `rwsl` 进入 Linux 管道得到 4976 行并正常 EOF；`WSLENV=FOO FOO=bar` 共享给 `cmd.exe` 输出 `FOO=bar`（未设 `WSLENV` 时不共享，与 `wsl.exe` 一致）；工作目录转换为 Windows 路径 `D:\DoubaoData\chats\2026-12-19\new-chat-5`；中文参数的输出码页表现与 `wsl.exe` 相同。
- 0.5.0 新增的 ConPTY 路径在同一环境真机验证。由于 agent 进程树里 `CreatePseudoConsole` 不可用（0x80070006），真实 ConPTY 通过 `explorer.exe` 启动批处理来运行 `rwsl.exe`（普通桌面上下文），Linux 侧用 Python `pty.fork()` + `TIOCSWINSZ` 驱动：`echo`（输出 `conpty-ok`、退出码 5 透传）、`stderr`（stdout/stderr 混排）、`size`（`[Console]::WindowWidth/Height` 返回 100/30）、`resize`（运行中把 pty 从 80×24 改为 111×35，子进程读到 111x35）、`input`（1 秒后向 pty master 写 `hello\r\n`，`set /p` 读到 `got:hello`，退出码 3）五个场景全部通过；回退路径也在 agent 进程树下验证（打印 `CreatePseudoConsole failed (HRESULT 0x80070006); falling back to pipe mode` 后 `echo` 场景通过），管道模式互操作回归正常（`echo pipe-ok` + 退出码 7、stderr 输出）。排查中用一个最小 Win32 C 探针确认：当父进程 stdout 被重定向到文件时，若走 ConPTY 的子进程 `STARTUPINFO` 未设 `STARTF_USESTDHANDLES`，Windows 11 25H2 会把父进程的文件句柄复制给它；设置该标志（句柄为 NULL）后输出正确回到伪控制台。

- 0.6.0 新增的 `--distribution-id` / `--system` / `--shutdown --force` / `--import-in-place` 在同一环境真机验证：`rwsl --system -- sh -c 'echo "D=$WSL_DISTRO_NAME U=$(id -un)"'` 输出 `D= U=wslg`（与 `wsl.exe --system` 一致），`rwsl --system -u root -- id -un` 输出 `root`，`rwsl -d Ubuntu-24.04 --system …` 同样进入系统发行版；`--distribution-id {c5038509-52a8-4103-92b5-2009af74e2ba}` 与无连字符写法都能在 Ubuntu-24.04 中执行命令（`D=Ubuntu-24.04 U=ubuntu`），`-d kali-linux --distribution-id …` 被覆盖为 Ubuntu，`--distribution-id … -d kali-linux` 报 `Distribution name already set`，全零 GUID 返回 `0x80040302`，非法 GUID 在解析阶段报错，`--distribution-id=…` 等号写法被拒绝；`--shutdown --force` 退出码 0，随后 `rwsl -l -v` 显示 Ubuntu-24.04 与 kali-linux 均为 Stopped，重新启动恢复正常；`--force` 单独出现报无效选项；`--import-in-place` 对不存在的文件返回 `0x80070003`、对非 VHDX 文件返回 `0x80070057`（对应 `wsl.exe` 的 `Wsl/Service/RegisterDistro/E_INVALIDARG`），缺参数在解析阶段报错；成功导入真实 ext4 VHDX 的路径未在本机验证（见已知限制）。

- 0.7.0 新增的 `--list --online`（`-l -o`）在同一环境真机验证：`rwsl -l -o` 退出码 0，经 WinINet 拉取官方 manifest 后输出的 29 行（中英文标题两行、空行、表头 + 25 个发行版）与 `wsl.exe -l -o` **逐行完全一致**；`rwsl -l -o -q` 与 `rwsl -l -o --running` 均输出同一份在线表并退出 0；`rwsl -l -o -v` 与 `rwsl -l -o --all` 打印帮助并以 -1 退出（对应本机 `wsl.exe` 打印用法并退出 -1）；单独 `rwsl -o` / `rwsl --online` 报 `Invalid command line option`；`rwsl --version` 显示 `rwsl 0.7.0`。注册表覆盖与 `file://` 本地 manifest 读取见“已知限制”。

- 0.8.0 新增的完整版本信息与选项解析对齐在同一环境真机验证：`rwsl --version` 输出 `rwsl 0.8.0` + 7 行（WSL 3.0.1.0 / 内核 6.18.40.1-1 / WSLg 1.0.79 / MSRDC 1.2.7214 / Direct3D 1.611.1-81528511 / DXCore 10.0.26100.1-240331-1435.ge-release / Windows 10.0.26200.8457），后 7 行与 `wsl.exe --version` **逐行完全一致**；`rwsl -v` 同样输出版本表且与 `wsl.exe --version` 对齐；`rwsl -v -l`、`rwsl -d Ubuntu-24.04 -v`、`rwsl -v -l -q` 均输出版本表，`rwsl -l -v` 为详细列表，`rwsl -l -q -v` 为帮助 + 退出 -1；`rwsl --verbose`、`-q`、`--all`、`-o`、`--online`、`-l --status`、`-l --version` 均报无效选项，`rwsl --status -l` 输出状态；`rwsl -l -o` / `rwsl -l -o -q` / `rwsl -l -o --all` 行为回归不变（`rwsl -l -o` 仍与 `wsl.exe -l -o` 逐行一致）。

- 0.10.0 新增的 `--debug-shell` 与 `-e` / `--shell-type` 解析边界在同一环境真机对照 `wsl.exe`（3.0.1.0，中文系统，普通权限）：`rwsl --debug-shell`、`--debug-shell x`、`--debug-shell --bad`、`--debug-shell -d Ubuntu-24.04`、`--debug-shell --help` 的 stdout 文本与退出码 1 均与 `wsl.exe` 一致（仅程序名按 `rwsl.exe` 提示），`--debug-shell=1` 被拒绝；`-e` / `--exec` 无后续参数、`-d Ubuntu-24.04 -e` 在解析阶段拒绝，`-e ""` / `--exec ""` 无输出退出 0，`-e "" x` / `--exec "" x` 被拒绝；`--shell-type bogus|noprofile|STANDARD|Login` 与 `--shell-type none`（不带命令、带 `-d` 或带空 `--`）全部被拒绝，`--shell-type none -- echo hi`、`standard echo hi`、`login echo hi` 正常执行，`--shell-type=…` 等号写法被拒绝。解析错误的提示文本与输出流（`rwsl` 为 stderr + 退出 1，`wsl.exe` 为本地化 stdout + -1）仍保持 rwsl 自己的风格，未逐字对齐；管理员连接调试管道的成功路径未在本机验证（见已知限制）。

- 0.11.0 的命令行解析收紧与 `wsl.exe`（3.0.1.0）实机抽样 + `microsoft/WSL` 源码（`wsl.h` / `CommandLine.h`）对齐：实机确认 `wsl.exe` 拒绝 `--distribution=…` / `--user=…` / `--cd=…` / `--user=` / `--shell-type=…` / `--debug-shell=1` 等号写法，并拒绝 `--shutdown --force x`；其余边界（各子命令等号形式、`--shutdown` 只允许 `--force`、`--force` 不可前置、`--set-default` / `--terminate` / `--unregister` / `--set-default-version` 禁尾随参数、`--setdefault` 别名、`-l -qv` 组合短选项与 `-l -l` 拒绝、`--manage -m/-r`、`--mount -b/-n/-t/-o/-p`）按同一版本 WSL 源码实现并由 30 个 CLI 单元测试覆盖；0.11.0 发布前本地电脑处于离线状态，未在 0.11.0 二进制上重新逐条执行 `wsl.exe` 对照（Windows 构建与测试由 GitHub Actions 完成）。**后续更正（0.13.0）**：本机 3.0.1.0 实测 `--set-default` / `--terminate` / `--unregister` / `--set-default-version` 并不拒绝尾随参数而是忽略，0.11 该项对齐有误，已在 0.13 修正。

- 0.12.0 的帮助 / 隐藏选项 / 终止符边界与 `wsl.exe`（3.0.1.0）实机对照：`wsl --help`、`--help x`、`--help --`、`--help --bad`、`--help -h` 均打印帮助并以 4294967295（-1）退出，`-h` / `-?` 报无效参数，`/?` 被当作 Linux 命令；`--parent-console` 缺参、`abc`、`1` 分别输出本地化错误并以 -1 退出；`wsl -l --` 退出 0，`wsl -l -- -q` 报无效 `-q`；`wsl --status --` / `--version --` 退出 0 且忽略尾随参数；`wsl --mount x -b` 报无效参数而 `-n/-t/-o/-p` 通过解析。Windows 本机构建的 0.12.0 debug 二进制实测：`rwsl --help` 与 `rwsl --help x` 均退出 -1，`rwsl -h` 退出 1，`rwsl --parent-console abc` 退出 1 报无效 PID，`rwsl --parent-console 1 --version` 退出 1 报 `AttachConsole(1) failed`（os error 87），`rwsl --mount none.vhd -b` 退出 1 报无效选项。`--parent-console` 的成功附加路径在本机自动测试环境中未验证：用 Python 辅助进程 `FreeConsole` + `AllocConsole` 后，系统 `wsl.exe` 与 `rwsl` 均得到 `AttachConsole` 句柄无效（os error 6）；失败路径与实现均按 `WslClient.cpp` 的 `FreeConsole` + `AttachConsole` 流程对齐。

- 0.13.0 的单值动词尾随参数、版本号与 `--export --format` / `--unmount` 修正，在重新安装的 Ubuntu-24.04（Ubuntu 24.04.5 LTS，用户 `ubuntu`，VHDX 位于 `E:\WSL\Ubuntu-24.04`）上真机验证：`wsl.exe --set-default Ubuntu-24.04 extra`、`--terminate Ubuntu-24.04 extra`、`--set-default-version 2 extra` 均退出 0；`--set-default-version 02` / `2x` 均解析为 2，`0x2` / `abc` 报“无法解析版本号”；`--export NoSuch out.tar --format TAR` 报“参数错误”，`--format tar` 等小写通过解析；`--unmount NoSuchDiskXYZ extra more` 进入服务层报文件不存在；`--import --version 02` / `--set-version Ubuntu-24.04 02` / `2x` 均按 2 处理。`rwsl` 0.13.0 debug 二进制对照：`--terminate Ubuntu-24.04 extra`、`--set-default Ubuntu-24.04 extra`、`--set-default-version 02 extra` 退出 0；`-s NoSuchXYZ extra` 报 distribution not found（服务层）；`--unmount NoSuchDiskXYZ extra` 报 DetachDisk file not found（服务层）；`--export NoSuch out.tar --format TAR` 退出 1 报 Invalid --format value；`rwsl -l -v` 列出 Ubuntu-24.04 与 kali-linux，`rwsl -d Ubuntu-24.04 -- sh -c 'id -un; echo ok'` 输出 `ubuntu` / `ok` 并退出 0。

- 0.14.0 的 `--cd` Windows 路径校验与所选发行版上下文在同一环境实测对照：`wsl --cd ~ -- pwd` / `--cd /tmp` 输出 `/home/ubuntu` / `/tmp`，`--cd C:\Windows` 输出 `/mnt/c/Windows`，`--cd C:/Windows/` 与 `--cd \\?\C:\Windows` 同样进入 `/mnt/c/Windows`，`--cd \\wsl.localhost\Ubuntu-24.04\tmp` 进入 `/tmp`；`wsl --cd C:\no\such\dir -- pwd` 与 `--cd \\wsl.localhost\Ubuntu-24.04\no\such -- pwd` 均退出 -1 报“系统找不到指定的路径 / ERROR_PATH_NOT_FOUND”，`--cd C:\Windows\System32\drivers\etc\hosts` 退出 -1 报“目录名称无效 / 0x8007010b”，`--cd C:Windows` 退出 -1 报“参数错误 / E_INVALIDARG”；Linux 不存在的路径 `/no/such/dir` 两边都记录 `chdir(/no/such/dir) failed 2`、输出 `/` 并退出 0。`rwsl` 0.14.0 debug 二进制：`--cd C:\no\such\dir` 退出 1 报 Windows directory not accessible（os error 3），`--cd ...\hosts` 退出 1 报 is not a directory，`--cd \\wsl.localhost\Ubuntu-24.04\no\such` 退出 1（os error 3），`--cd C:Windows` 退出 1 报非绝对 Windows 路径；`--cd ~` / `/tmp` / `C:\Windows` / `C:/Windows/` / `\\?\C:\Windows` / `\\wsl.localhost\Ubuntu-24.04\tmp` 分别输出 `/home/ubuntu` / `/tmp` / `/mnt/c/Windows` / `/mnt/c/Windows` / `/mnt/c/Windows` / `/tmp` 并退出 0；`--cd /no/such/dir` 与 `wsl.exe` 一样回退 `/` 且退出 0。

- 0.15.0 的空字符串选项值在同一环境实测对照（`wsl.exe` 3.0.1.0 vs `rwsl` 0.15.0 debug 二进制）：`wsl -d "" -- id` → 分发不存在，`rwsl -d "" -- id` → `GetDistributionId failed (0x80070057)` 退出 1；`wsl -u "" -- id` → “找不到用户 / WSL_E_USER_NOT_FOUND”，`rwsl -u "" -- id` → `the specified user does not exist inside the distribution` 退出 1（修复了此前空用户名被 COM 当作默认用户、以 ubuntu 身份成功执行的偏差）；`wsl --cd "" -- pwd` / `--shell-type "" -- echo hi` / `--distribution-id "" -- id` 均报参数错误，`rwsl` 对应 `--cd ""` 路径错误、`--shell-type ""` 无效外壳类型、`--distribution-id ""` 无效 GUID，均退出 1；`wsl --set-default ""` / `--export "" out.tar` / `--manage "" --compact` 均进入服务层报错，`rwsl` 同样进入服务层退出 1 且 `--status` 确认默认发行版仍为 Ubuntu-24.04；`rwsl -u ubuntu -- id -un` 输出 `ubuntu` 退出 0。

- 0.16.0 的列表/状态组合在同一环境对照 `wsl.exe` 3.0.1.0 实测：`wsl --status --help` / `--status --version` 输出状态并退出 0，`wsl --version --help` / `-v --help` / `--version --status` 输出版本并退出 0；`wsl -l --running -v` 与 `-l -v --running` 输出含 Stopped 发行版的完整详细表；`wsl -l -q -v` / `-l -qv` / `-l -vq` / `-l --running -qv` 打印帮助并退出 -1；`rwsl` 0.16.0 debug 二进制逐项对齐（状态/版本立即生效、`-l --running -v` 显示全部详细表格、`-l --running -q` 仅运行中名称、quiet+verbose 帮助 + -1），`cargo test --workspace` 96 个测试通过、clippy 无警告。

- 0.17.0 的 `rwslpath` / `--cd` 边界在同一环境对照 `wsl.exe` 3.0.1.0 与 `wslpath` 实测：空输入各模式输出 `.`、`-a -u ""` 按 cwd 解析；`\Windows`、`/mnt/c/Users/`、`\\?\UNC\...` 均与 `wslpath` 同样报错；`-w` 的 `a\b` → `a\uf05cb`、`a//b` → `a\b`、`./x` → `x`、`a/../b` → `b`、`a/b/../` → `a\`、`a/b//` → `a\b\`；在匹配 cwd（`E:\rwsltmp` ↔ `/mnt/e/rwsltmp`）下 `.`、`./`、`a/../../b`、`../x`、`-a -u ""`、`-a -w ""` 输出逐字一致；`--cd \\wsl$\kali-linux\tmp` / `--cd \\?\UNC\...` 均打印翻译失败并进入 `/home/ubuntu`（`-u root` 为 `/root`）退出 0；符号链接差异确认为独立 `rwslpath` 的既有已知限制。`cargo test --workspace --locked` 96 个测试通过、clippy 无警告。

- 0.18.0 的 CLI 动词帮助 / 缺参 / 尾随参数 / 未实现提示审计在同一环境对照 `wsl.exe` 3.0.1.0 实测：`--export` 缺位置参数（0 或 1 个，含只带 `--format`）、`--mount` 缺磁盘、`--import-in-place` 位置参数数量不为 0 或 2 时均打印顶层帮助并退出 -1；`--import-in-place` 的两个任意 token（含 `--vhd` 这类选项形态）原样交给服务层；`--export` / `--import` / `--manage` / `--mount` 多余位置参数报 `Invalid command line option: <多出的 token>`；`--export --help` / `--import --help` / `--mount --help` / `--manage --help` 仍在动词内报无效选项；`--unmount --help` 继续把整段余下参数当作磁盘路径；`--install` / `--update` / `--uninstall` / `--web-download` / `--no-distribution` / `--no-launch` / `--enable-wsl1` / `--fixed-vhd` 全部消费尾随参数（包括 `--help`）并输出未实现提示，不会误触发帮助或选项解析。`cargo test --workspace --locked` 97 个测试通过、clippy 无警告。残余差异：解析错误仍是 stderr + 退出 1（`wsl.exe` 为本地化 stdout + -1）；`--import` 缺参在 `wsl.exe` 为服务层 `Wsl/E_INVALIDARG`，`--set-version` 仅 1 个参数时先按发行版名查询，`--manage` 缺 action 在 `wsl.exe` 先查发行版是否存在；这些前置校验顺序差异未逐字复制。

- 0.19.0 的 `--export --vhd` / `--import --vhd` 在同一环境（Windows 11 25H2 + WSL 3.0.1.0）真机端到端验证：`wsl --shutdown` 后 `wsl.exe --export Ubuntu-24.04 ubuntu-wsl.vhdx --vhd` 与 `rwsl --export Ubuntu-24.04 ubuntu-rwsl.vhdx --vhd` 均退出 0 并输出“操作成功完成。”，两份 VHDX 均为 5,608,833,024 字节、文件头 `vhdxfile`（先 `wsl --terminate` 仍报共享冲突，说明需 `wsl --shutdown` 释放文件句柄）；`rwsl --import rwsl-vhd-test-a <目录> ubuntu-rwsl.vhdx --vhd` 创建隔离发行版成功，`rwsl -d rwsl-vhd-test-a -- sh -c 'echo "U=$(id -un) H=$(hostname)"'` 输出 `U=ubuntu H=DESKTOP-9D23LEN`、退出 0，随后 `rwsl --terminate` / `rwsl --unregister` 清理成功；运行中导出时 `wsl.exe` 报 `Wsl/Service/ERROR_SHARING_VIOLATION`（退出 -1），`rwsl` 报 `ExportDistribution failed (0x80070020)`（退出 1）且不留下半成品文件。`cargo test --workspace --locked` 97 个测试通过、clippy 无警告。

- 0.22.0 发布验收版：汇总 0.16.0–0.21.0 真机对齐结果，运行时代码与 0.21.0 相同；`cargo test --workspace --locked` 97 项测试通过、`cargo clippy --workspace --all-targets -- -D warnings` 通过；重新触发 GitHub Actions 的 CI 与 Release，并验证 Release 资产 `rwsl-v0.22.0-windows-x64.zip` 解压后的 `rwsl.exe --version` 输出 `rwsl 0.22.0`。已知未完成项仅 T3：系统安全策略禁止磁盘分区/格式化，无法自动创建小型 ext4 VHDX，`--import-in-place` 成功路径待人工准备测试盘验证。

- 0.21.0 新增可重复的 Windows 互操作端到端回归脚本 `tests/interop_e2e.py`（pipe + ConPTY）。在 Windows 11 25H2 + WSL 3.0.1.0 真机验证：`--mode pipe --impl both` 下 `rwsl` 与 `wsl.exe` 各 5/5 通过（退出码 7 透传、stdout/stderr 分离、stdin `got:hello-stdin` 与退出码 3、Linux 管道 `findstr`、WSLENV 共享 `FOO=bar`、`/p` 路径翻译为 `C:\Windows`、未设置 WSLENV 的变量不泄漏）；在 `explorer.exe` 启动的普通桌面上下文（pywinpty 3.1.2，初始 24×100）运行 `--mode all`，`rwsl` 10/10 通过（ConPTY：`echo conpty-ok` 输出 VT 序列且退出码 5、stdout/stderr 合流为 `out-line`/`err-line`、向 `prompt:` 写入 `hello\r\n` 得到 `got:hello` 且退出码 3、PowerShell 先读到 24×100 后运行中 resize 到 35×111 读到 `111`/`35` 且退出码 4、WSLENV 共享与 `/p` 路径翻译为 `C:\Windows`，输出无 `falling back to pipe mode`）。同一 ConPTY 模式在受限 agent 进程树中运行时会检测到 `CreatePseudoConsole failed` 并 5/5 明确失败（提示切到普通桌面）；`--impl wsl --mode conpty` 在本机 pywinpty 外层 ConPTY 下运行 `.exe` 会挂起无输出（`wsl.exe` 的非互操作 Linux 命令与 `--system` 正常），因此 ConPTY 自动回归以 `rwsl` 为对象，未观察到 `rwsl` 侧需要修改的偏差。`cargo test --workspace --locked` 97 个测试通过、clippy 无警告。
- 0.20.0 的 `--system` 交互式默认 shell 在同一环境（Windows 11 25H2 + WSL 3.0.1.0）用 Windows ConPTY（pywinpty 3.1.2，pty 窗口 24×100）真机对照 `rwsl.exe` 与 `wsl.exe`：无命令启动默认为 WSLg 系统发行版的登录 bash（提示符 `wslg [ /mnt/c/... ]$`，`U=wslg`、`HOME=/home/wslg`、`SHELL=/bin/bash`、`ARGV0=-bash`、`stty size` 为 `24 100`）；`--system -u root` 提示符为 `root@DESKTOP-9D23LEN [ ... ]#`（`U=root`、`HOME=/root`、`ARGV0=-bash`、尺寸 `24 100`）；向 pty 输入 `echo __READY__`、用户/环境查询与 `exit 17` / `exit 23` 后，两端都输出 `logout` 并以对应退出码退出（0x11 / 0x17），启动时的 `wsl: Failed to mount Y:\, see dmesg for more details.` 无害警告也一致。交互式路径未发现需要修改 `rwsl` 的偏差。`cargo test --workspace --locked` 97 个测试通过、clippy 无警告。

## 许可

MIT，见 [LICENSE](LICENSE)。`wslservice.idl` 中的接口定义来自 [microsoft/WSL](https://github.com/microsoft/WSL)（MIT License，Copyright (c) Microsoft Corporation）。
