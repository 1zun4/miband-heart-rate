# 小米手环心率

[English](README.md)

读取小米手环广播的心率，并用它做两件事：提供一个网页，可在 OBS 中作为浏览器源
添加；以及把心率数值通过 OSC 发送给任何监听的程序。

![挂件](doc/widget.png)

网页背景是透明的，所以在 OBS 中只会看到挂件本身叠加在画面上。

## 需要准备

- 一只能共享心率的小米手环。已在小米手环 10 上测试。
- 一台带蓝牙的电脑：Windows 10 及以上、macOS 或 Linux。
- Linux 上需要 BlueZ，大多数桌面系统已自带。

## 安装

从[发布页](https://github.com/1zun4/miband-heart-rate/releases)下载对应系统的
可执行文件，或者自己编译：

```sh
cargo install --git https://github.com/1zun4/miband-heart-rate
```

在 Linux 上编译需要 D-Bus 头文件：

```sh
sudo apt install libdbus-1-dev pkg-config    # Debian、Ubuntu
sudo pacman -S dbus pkgconf                  # Arch
```

## 设置

运行程序。第一次运行会引导你完成四个步骤。

![设置](doc/setup.png)

1. **打开心率广播。** 在手环上进入设置，找到"心率广播"，开启广播并保持佩戴。
2. **找到你的手环。** 程序会扫描并显示找到的设备。如果附近有多个心率设备，你可以
   从列表中选择自己的那一只。如果系统需要配对，程序会完成配对。
3. **确认能收到心率。** 程序会连接并等待一次真实的心率读数，确认可用之后才保存。
4. **发送到别的程序。** 可选。如果只想要 OBS 挂件，选择否即可。

你的选择会被保存。之后每次运行都会直接开始，不再提问。

![运行中](doc/running.png)

想修改设置，用 `--reconfigure` 重新运行。

## 在 OBS 中显示

1. 在场景中添加一个**浏览器**源。
2. 地址填程序打印出的那一个，`http://127.0.0.1:3030`。
3. 宽高设置为大约 300 × 340。

不要勾选"不可见时关闭源"，这样切换场景时挂件会保留历史曲线。即使勾选了，挂件
在重新显示时也会立刻把完整历史重新画出来。

## 修改外观

挂件完全通过 CSS 自定义属性来控制样式。把你的修改写进浏览器源的**自定义 CSS**
框里，它们会叠加在内置样式之上，所以只需要写想改的部分。

| 样式 | 自定义 CSS |
| --- | --- |
| ![只有圆环](doc/widget-style-ring.png) | `:root { --hr-accent: #7dd3fc; --hr-fg: #f0f9ff; }`<br>`.hr__history { display: none; }` |
| ![只有数字](doc/widget-style-number.png) | `:root { --hr-size: 200px; --hr-fg: #bef264; }`<br>`.hr__ring,`<br>`.hr__history { display: none; }` |
| ![更大](doc/widget-style-large.png) | `:root { --hr-size: 300px; --hr-accent: #fff;`<br>`  --hr-ring-width: 3.5; --hr-value-weight: 300; }` |

### 属性

| 属性 | 默认值 | 作用 |
| --- | --- | --- |
| `--hr-size` | `240px` | 整个挂件的大小，其余部分随之缩放。 |
| `--hr-accent` | `#ff5470` | 圆环、心跳标记和曲线的颜色。 |
| `--hr-fg` | `#ffffff` | 数字的颜色。 |
| `--hr-muted` | 白色 55% | "BPM" 和曲线下方的标签。 |
| `--hr-track` | 白色 16% | 圆环未填充的部分。 |
| `--hr-bg` | `transparent` | 页面背景。 |
| `--hr-font` | 系统无衬线 | 数字使用的字体。 |
| `--hr-label-font` | 系统等宽 | 标签使用的字体。 |
| `--hr-value-size` | 尺寸的 30% | 数字大小。 |
| `--hr-value-weight` | `600` | 数字粗细。 |
| `--hr-label-size` | 尺寸的 5.2% | 标签大小。 |
| `--hr-ring-width` | `1.8` | 圆环粗细，单位为 `--hr-size` 的百分之一。 |
| `--hr-ring-track-width` | `0.6` | 未填充部分的粗细。 |
| `--hr-dot-size` | `5` | 心跳标记大小，单位为 `--hr-size` 的百分之一。 |
| `--hr-history-height` | 尺寸的 24% | 曲线高度。 |
| `--hr-line-width` | `1.5px` | 曲线粗细。 |
| `--hr-fill-opacity` | `0.1` | 曲线下方填充的深浅。 |
| `--hr-gap` | 尺寸的 6% | 各部分之间的间距。 |
| `--hr-halo` | 深色阴影 | 文字后面的阴影，设为 `none` 可去掉。 |
| `--hr-shadow` | 深色阴影 | 圆环和曲线后面的阴影，设为 `none` 可去掉。 |
| `--hr-pulse-scale` | `1.9` | 心跳标记的跳动幅度，设为 `1` 则不跳动。 |

### 可以隐藏的部分

挂件的每个部分都有对应的类名，可以对它设置 `display: none`。

| 类名 | 部分 |
| --- | --- |
| `.hr` | 全部 |
| `.hr__gauge` | 圆环和数字 |
| `.hr__ring` | 圆环 |
| `.hr__ring-dot` | 心跳标记 |
| `.hr__value` | 数字 |
| `.hr__unit` | "BPM" 字样 |
| `.hr__status` | 没有读数时出现的那一行 |
| `.hr__history` | 曲线及其标签 |
| `.hr__spark` | 曲线，保留标签 |
| `.hr__scale` | 曲线下方的标签 |

### 没有读数时

挂件不会把旧数字当作当前值继续显示。最外层元素带有 `data-state` 属性，可以针对
它写样式。

| 状态 | 含义 |
| --- | --- |
| `live` | 正在佩戴的手环传来的最新读数。 |
| `no-contact` | 手环报告自己没有戴在手腕上。 |
| `stale` | 已连接，但最近没有收到数据。 |
| `offline` | 未连接。 |

```css
/* 只在有实时读数时显示挂件 */
.hr:not([data-state="live"]) { opacity: 0; }
```

## OSC

开启 OSC 后，每个新读数都会作为一个整数发送到一个地址。没有读数时不会发送，
重复的数值会被跳过。

```
/avatar/parameters/HR   i   78
```

地址、目标和端口都可以在设置过程中指定，也可以用 `--osc-host`、`--osc-port`
和 `--osc-address`。接收程序在同一台电脑上时使用 `127.0.0.1`。

## 配置文件

配置保存在一个可以手动编辑的文件里。运行 `--print-config-path` 可以查看位置。

- Linux：`~/.config/miband-heart-rate/config.toml`
- macOS：`~/Library/Application Support/miband-heart-rate/config.toml`
- Windows：`%APPDATA%\miband-heart-rate\config.toml`

```toml
[device]
id = "..."                  # 设置过程中选定
name = "Xiaomi Smart Band 10"

[server]
host = "127.0.0.1"          # 填 0.0.0.0 可从另一台电脑访问
port = 3030

[widget]
history_seconds = 60        # 曲线显示多长时间，10 到 3600
min_bpm = 50                # 圆环在此心率时为空
max_bpm = 180               # 圆环在此心率时为满
stale_after_seconds = 10    # 静默这么久之后不再显示数字

[osc]
enabled = false
host = "127.0.0.1"
port = 9000
address = "/avatar/parameters/HR"
```

## 命令行选项

选项只对本次运行生效，不会改动配置文件。

```
--reconfigure           重新走一遍引导设置
--simulate              使用模拟数据，不连接手环
--config <FILE>         从别的位置读写配置
--print-config-path     打印配置文件位置后退出
--host <ADDRESS>        挂件监听的地址
--port <PORT>           挂件监听的端口
--history <SECONDS>     曲线显示的秒数
--osc / --no-osc        打开或关闭 OSC
--osc-host <ADDRESS>    OSC 发送目标地址
--osc-port <PORT>       OSC 发送目标端口
--osc-address <PATH>    OSC 地址路径
-v, --verbose           显示更多运行信息
```

## 出问题时

**找不到手环。** 心率广播过一段时间会自动关闭。在手环上重新打开，然后用
`--reconfigure` 运行。

**找到了手环但连不上。** 手环只在广播期间接受连接。看一下手环屏幕，并确认没有
别的程序正连着它——手机 App 占用连接会让本程序连不上。

**挂件显示的是横杠而不是数字。** 说明没有收到数据。圆环下方的那一行会说明原因，
控制台会给出更详细的信息。

**端口被占用。** 用 `--port` 换一个端口，并在 OBS 中改成相同的地址。

**OSC 收不到数据。** 确认地址和端口与接收程序一致，并且没有被防火墙挡住。加上
`-v` 运行可以看到发送情况。

## 作为库使用

关闭默认特性后，本 crate 只包含蓝牙部分：查找手环、连接，并在取消之前持续
收到读数和连接状态变化。

```toml
[dependencies]
miband-heart-rate = { git = "https://github.com/1zun4/miband-heart-rate", tag = "v0.1.0", default-features = false }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```rust
use miband_heart_rate::{BleError, CancellationToken, SCAN_TIMEOUT, Update, adapter, discover, run};

#[tokio::main]
async fn main() -> Result<(), BleError> {
    let adapter = adapter().await?;
    let found = discover(&adapter, SCAN_TIMEOUT).await?;
    let band = found.into_iter().next().ok_or(BleError::DeviceNotFound)?;

    run(adapter, band.into(), CancellationToken::new(), |update| match update {
        Update::Reading { bpm, .. } => println!("{bpm} bpm"),
        Update::Link(link) => println!("{link:?}"),
    })
    .await;
    Ok(())
}
```

## 参与开发

`--simulate` 会运行除蓝牙以外的所有部分，用模拟读数驱动挂件。它不需要手环也
不需要设置，是调试挂件最快的方式：

```sh
cargo run -- --simulate
```

```sh
cargo test
cargo clippy --all-targets
cargo fmt --check
```

## 致谢

本项目 fork 自 [Tnze/miband-heart-rate](https://github.com/Tnze/miband-heart-rate)，
原始挂件设计来自 [StudyLeaks/heartbeat](https://github.com/StudyLeaks/heartbeat)。

使用 MIT 许可证，见 [LICENSE](LICENSE)。
