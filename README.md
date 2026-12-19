# rwsl — 用 Rust 重写的 WSL 用户态

[![CI](https://github.com/gyy147852qq-boop/rwsl/actions/workflows/ci.yml/badge.svg)](https://github.com/gyy147852qq-boop/rwsl/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

`rwsl` 是对 Windows Subsystem for Linux（WSL）**用户态层**的原生 Rust 重写，**零外部 crate 依赖**（只用标准库 + 手写 FFI 声明）。

它不调用 `wsl.exe`，也不链接 `wslapi.dll`，而是像微软自己的客户端那样，直接通过 COM 接口 `ILxssUserSession` 与后台服务 `wslservice.exe` 通信：

```
rwsl (Rust)  ──COM/ILxssUserSession──▶  wslservice.exe ──▶  WSL 2 虚拟机 / WSL 1 进程
   │
   ├─ rwsl      命令行：-d / -u / --cd / -e / -l / -v / -t / --shutdown / --status / --version / --export / --import / --set-version / --manage / --mount / --unmount …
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
| 服务端 `wslservice.exe`、WSL 2 轻量虚拟机、Linux 内核、init / relay（guest 侧）、ext4 VHDX | C/C++/Rust 混合 | ❌ 仍由微软组件承担 |

换句话说：**从你的命令行到 WSL 服务之间的一切都是 Rust 写的**；虚拟机、内核和发行版文件系统本身仍由已安装的 WSL 提供。`rwsl` 的定位是 WSL 的"客户端 / 前端"重写，而不是重新发明虚拟机。

## 安装与构建

需要 **Windows 10 2004+ / Windows 11**，已安装 WSL（MSI / Store 版 WSL 3.x 最佳，也兼容系统自带组件）。

```powershell
# 从源码构建（只需要 Rust 工具链，没有任何第三方依赖要下载）
cargo build --release
# 产物：target\release\rwsl.exe 与 target\release\rwslpath.exe
```

或者直接下载 Releases 里的 `rwsl-v0.3.0-windows-x64.zip`，解压后把目录加入 `PATH`。

## 用法

`rwsl` 的参数语法与 `wsl.exe` 兼容：选项在前，第一个非选项 token 就是要在 Linux 里执行的命令。

```powershell
rwsl                              # 在默认发行版里启动交互式登录 shell（与 wsl.exe 一致）
rwsl -d Ubuntu-24.04 -- uname -a  # 在指定发行版里执行命令
rwsl -d Ubuntu-24.04 -u root -e ls -la /root    # -e：直接执行，不经过默认 shell
rwsl -d Ubuntu-24.04 --cd /tmp -- ls            # 指定 Linux 工作目录
rwsl -d Ubuntu-24.04 --cd D:\WSL\Distro -- ls   # Windows 路径会被自动转换
rwsl -l                           # 列出全部发行版（标题行 + 名称，默认项带 (默认值)）
rwsl -l -v                        # 表格：* 默认，英文状态（Running/Stopped），WSL 版本
rwsl -l --running -q              # 只列正在运行的，只输出名字
rwsl --status                     # 默认发行版 / 默认版本
rwsl --version                    # rwsl 自身版本 + 已安装 WSL 版本 / 内核版本 / Windows 版本
rwsl -t Ubuntu-24.04              # 终止发行版
rwsl --shutdown                   # 关闭 WSL 虚拟机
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

rwsl --set-version Ubuntu-24.04 1        # WSL 2 → WSL 1，反向同理

# --manage：针对已注册发行版的单步维护操作（一次一个动作）
rwsl --manage Ubuntu-24.04 --set-default-user alice
rwsl --manage Ubuntu-24.04 --resize 2TB
rwsl --manage Ubuntu-24.04 --move D:\WSL\Ubuntu-moved
rwsl --manage Ubuntu-24.04 --compact
rwsl --manage Ubuntu-24.04 --set-sparse true               # 需 VHD 位于稀疏磁盘，否则提示加 --allow-unsafe
rwsl --manage Ubuntu-24.04 --set-sparse true --allow-unsafe
rwsl --manage Ubuntu-24.04 --set-sparse false              # 改回前先 rwsl --shutdown
```

`--import` 默认带 `--no-oobe` 语义（不启动首次登录初始化），与 `wsl.exe --import` 的默认行为一致；`--vhd` 等价于 `--format vhd`。`--resize` / `--set-sparse` 需要发行版完全停止，必要时先执行 `rwsl --shutdown`。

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

`rwsl --help` / `rwslpath -h` 可查看完整说明。`--install`、`--update`、`--debug-shell`、`--web-download`、`--import-in-place` 等较重的管理动词暂未实现，会明确提示改用系统 `wsl.exe`。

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

`Flags` 参数是服务的 `LXSS_CREATE_INSTANCE_FLAGS_*` 位域，**不是** `wsl.exe` 客户端的 `LXSS_LAUNCH_FLAG_*`（`svccomm.cpp` 会先做转换）。`rwsl` 固定传 `ALLOW_FS_UPGRADE (0x1)`，交互式默认 shell / `--shell-type login` 时加 `SHELL_LOGIN (0x10)`（此时 Filename 必须为空）。各位的取值已在 WSL 3.0.1.0 上逐一实测确认：`0x2` = `OPEN_EXISTING`（发行版未运行时返回 `E_NOT_SET`）、`0x4` = `IGNORE_CLIENT`、`0x8` = `USE_SYSTEM_DISTRO`、`0x10` = `SHELL_LOGIN`（带 Filename 时返回 `E_INVALIDARG`）。另外调用前必须先 `WSAStartup(2.2)`，否则 RPC 在接收服务返回的 socket 句柄时会以 `WSANOTINITIALISED (0x8007276D)` 失败。

- **WSL 2**：服务不返回进程句柄，而是返回 5 个 socket —— `stdin`、`stdout`、`stderr`、`control`、`interop`。`rwsl` 起线程做双向中继；`control` 通道保持打开并转发终端尺寸变化（`LxInitMessageWindowSizeChanged`，20 字节）；主线程按 `MESSAGE_HEADER` 帧读取 `interop` 通道，收到 `LxInitMessageExitStatus`（type 9）后把消息原样回发作为确认，并返回其中的退出码。
- **WSL 1**：服务返回的是 LX 进程句柄，不适用 `WaitForSingleObject`（会永久阻塞）。`rwsl` 与 `wsl.exe` 的 `LxBusClientWaitForLxProcess` 一样，对该句柄发 `DeviceIoControl(0x2200D3)`（`LXBUS_IPC_LX_PROCESS_IOCTL_WAIT_FOR_TERMINATION`，4 字节入出联合体：输入超时 `INFINITE`，输出等待状态），再按 `WIFEXITED` 规则解码退出码。

### 3. 终端（`crates/rwsl-service/src/console.rs`）

进入时保存 `CONIN$` / `CONOUT$` 的模式与代码页并切到 UTF-8：输入开启窗口事件与 VT 输入、关闭回显 / 行输入 / 处理输入；输出开启 VT 处理与 `DISABLE_NEWLINE_AUTO_RETURN`（不支持则回退）。退出时全部恢复，对应 WSL 的 `ConsoleState.cpp`。

### 4. `rwsl-core`（跨平台，纯 Rust，可在任何系统上跑测试）

- `wslpath`：Windows ↔ WSL 路径转换，含 `\\wsl$\` / `\\wsl.localhost\`、`/mnt/<盘符>`、`..` 归一化、相对路径规则，与真实 `wslpath` 的 20 多条用例逐条对照；
- `guid`：Win32 `GUID` 内存布局与文本互转，及 `CLSID_/IID_` 常量；
- `distro`：`LxssDistributionState`、`LXSS_DISTRO_FLAGS_*` 与列表标签；
- `config`：`.wslconfig`（`[wsl2]`、`[experimental]`…）与 `/etc/wsl.conf`（`[boot]`、`[automount]`、`[network]`、`[interop]`、`[user]`）解析；
- `size`：`8GB` / `512MB` 之类的大小解析与格式化。

### 5. 发行版管理（`crates/rwsl-service/src/transfer.rs`）

`ILxssUserSession` 的其余 vtable 槽位对应 WSL 的管理能力：`SetVersion`(17)、`ExportDistribution`(18) / `ExportDistributionPipe`(19)、`AttachDisk`(20)、`DetachDisk`(21)、`MountDisk`(22)、`MoveDistribution`(25)、`CompactDistribution`(26)、`ResizeDistribution`(12)、`SetSparse`(14)、`RegisterDistributionPipe`(5)。

- **导出 / 导入**：`ExportDistribution` / `ImportDistribution` 需要传入一个**真实文件句柄**（或管道句柄），服务直接往里面写 tar/VHD 流，因此 `--export` 先创建目标文件或用 `GetStdHandle` 拿 stdout 管道，`--import ... -` 从 stdin 管道读；gzip / xz 压缩由服务端按 flags（`EXPORT_FLAG_GZIP=2`、`XZIP=4`）完成。
- **stderr 中继**：`resize` / `compact` / `export` 等长操作会由服务往 stderr 句柄写进度（如 `e2fsck`、`resize2fs` 输出）。`rwsl` 用 `CreatePipe` 造一条匿名管道，把写端作为 `system_handle` 传给服务，后台线程把读端内容实时转发到本进程 stderr，调用结束后关闭写端并 join 线程。
- **`--set-default-user`**：先用 `rwsl -d <distro> -u root -- /usr/bin/id -u <user>` 取到 uid，再调 `ConfigureDistribution(uid, LXSS_DISTRO_FLAGS_UNCHANGED)` 写回。
- **`--set-sparse`**：非稀疏磁盘上设 `true` 会被服务以 `0x80070057` 拒绝（与 `wsl.exe` 相同），`--allow-unsafe` 对应 `allow_unsafe` 标志；改回 `false` 前必须先 `--shutdown`，否则服务报共享冲突 `0x80070020`。
- **`--resize`**：参数在 CLI 层解析为字节数（支持 `2TB`、`512MB` 等写法），服务会依次跑 `e2fsck` / `resize2fs`；要求发行版完全停止（仅 Stopped 但 VM 未关时服务返回 `0x8004030C`，与 `wsl.exe` 一致）。
- **`--mount` / `--unmount`**：流程与 `WslClient.cpp` 的 `Mount()` / `Unmount()` 一致。`--mount` 先把磁盘附加到 WSL 2 虚拟机（`AttachDisk`，`--vhd` 用 `LXSS_ATTACH_MOUNT_FLAGS_VHD` 并把路径规范成绝对路径，否则用 `PASS_THROUGH`）；非 `--bare` 时再对同一路径调 `MountDisk(Disk, Flags, PartitionIndex, Name, Type, Options)`，服务返回的 `MountName`（`CoTaskMem` 字符串）就是 `/mnt/wsl/` 下的目录名。`--vhd` 时若错误为"已附加"（`0x80040312` / `0x80040318`）会忽略并继续挂载其它分区，与 `wsl.exe` 一致。`--unmount` 调 `DetachDisk`，遇到 `ERROR_FILE_NOT_FOUND`（`0x80070002`）会用绝对路径重试一次；`Result` 非 0 时按负的 Linux errno 打印失败信息。

## 工程结构

```
rwsl/
├── Cargo.toml                 # workspace（release: LTO、strip、opt-level="s"、panic=abort）
├── crates/
│   ├── rwsl-core/             # 跨平台：wslpath / guid / distro / config / size
│   ├── rwsl-service/          # Windows：COM 客户端、注册表、控制台、进程启动与中继、发行版管理（transfer.rs）
│   └── rwsl-cli/              # 两个可执行文件：rwsl 与 rwslpath（手写参数解析）
└── .github/workflows/         # ci.yml（测试 + clippy + 构建）与 release.yml（打 tag 自动发版）
```

## 测试

```powershell
cargo test --workspace          # rwsl-core + rwsl-cli 共 45 个单元测试
cargo clippy --workspace --all-targets -- -D warnings
```

- 在 Linux 上也能跑 `cargo test -p rwsl-core -p rwsl-cli`（不含 Windows 专用模块）；
- `cargo check --workspace --target x86_64-pc-windows-gnu` 可对 Windows 专用代码做类型检查。

## 已知限制

- 尚未实现：`--install` / `--update` / `--debug-shell` / `--web-download` / `--no-launch` / `--enable-wsl1` / `--fixed-vhd` / `--import-in-place`；
- `--export --vhd` 与 `--import --vhd` 的代码路径已按 IDL 实现，但在本机测试用小型发行版上，服务端和真实 `wsl.exe --vhd` 一样返回 `WSL_E_EXPORT_FAILED`（疑似依赖该发行版支持 VHD 导出），因此 VHD 路径未在真机成功验证；
- WSL 2 的 Windows 互操作（在 Linux 里执行 `.exe`，`LxInitMessageCreateProcessUtilityVm`）未实现，收到该消息时忽略；
- `ILxssUserSession` 是微软的内部接口，跨 WSL 版本可能变化；本项目按 WSL 3.x（MSI / Store 版）的 IDL 实现，服务端仍是已安装的 WSL，因此只应与它自带的客户端版本配套使用；
- 已在 Windows 11 25H2（build 26200）+ WSL 3.0.1.0 上对照 `wsl.exe` 与 `wslpath` 真机验证：`-l` / `-l -v` / `-l --running` / `-l -q`（含中文系统下的标题、默认项后缀与英文状态列）、停止状态的发行版首次启动、stdin 管道、stdout/stderr 分离、退出码透传、`--cd` Windows 路径、`-u root` / 不存在的用户报错、`-t` / `--shutdown`、`rwslpath -a -u` / `-w`；
- 0.2.0 新增管理动词在同一环境真机验证：用自制的 ~4 MB 精简 rootfs 导入两个发行版，`--export` 的 tar 与 `wsl.exe --export` 结果 SHA-256 完全一致（75 个条目逐条一致）；`--export` 到 stdout 管道、`--import` 从 stdin 管道、`--format tar.gz` 导出并导入、`--set-version` 1↔2 往返（WSL 1 下进程正常退出且退出码正确透传）、`--set-default-user`（成功与不存在用户报错）、`--move`（注册表 BasePath 更新且可运行）、`--resize 2TB`、`--compact`、`--set-sparse true/false`（含 `--allow-unsafe` 与共享冲突、非稀疏盘拒绝等与 `wsl.exe` 一致的错误码）全部通过；WSL 1 下原 `WaitForSingleObject` 挂起问题改用 lxbus IOCTL 后修复。其他 WSL 版本未测试。
- 0.3.0 新增的 `--mount` / `--unmount` 在同一环境真机验证：用一个带 ext4 的 96 MB VHDX 测试，`rwsl --mount <vhdx> --vhd` 成功挂载为 `/mnt/wsl/DWSLrwslmounttestvhdx`（挂载名与 `wsl.exe` 完全一致），在 Ubuntu 内可读写该分区内容；`--name`、`--options ro`（`/proc/mounts` 显示 `ro`，写入被拒）、`--partition 0`、`--bare`（仅附加为块设备，不产生挂载点）、相对路径自动转绝对路径全部通过；`--partition 1`（ENOENT → `Linux error 2`）、`--type bogus`（ENODEV → `Linux error 19`）的退出码与错误号与 `wsl.exe` 一致；`--unmount <vhdx>`（含相对路径与 `ERROR_FILE_NOT_FOUND` 重试）与 `--unmount`（全部卸载）均成功，挂载目录被移除；不存在文件、非管理员挂载 `\\.\PhysicalDrive99`（`0x80040315`）的报错与 `wsl.exe` 对应。物理磁盘的真实挂载（非 VHD）因需要管理员权限未在本机验证。

## 许可

MIT，见 [LICENSE](LICENSE)。`wslservice.idl` 中的接口定义来自 [microsoft/WSL](https://github.com/microsoft/WSL)（MIT License，Copyright (c) Microsoft Corporation）。
