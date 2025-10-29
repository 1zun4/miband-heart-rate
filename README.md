# MiBand Heart Rate for OBS

> This edition listening at <http://127.0.0.1:3030> so you can use it on OBS browser source.
>
> 该版本在 <http://127.0.0.1:3030> 监听HTTP请求，你可以在 OBS 中将其添加为浏览器源。以在直播时显示心率。

A Demo of reading "Shear heart rate data" of Xiaomi Smart Band 10. Enable the option in official App is required.

接收小米手环10 "运动心率广播" Demo，需在手环设置-心率广播中开启广播功能。

## New Feature: OSC Support

Now supports sending heart rate data via OSC protocol.

新增 OSC 协议支持，可以将心率数据发送到支持 OSC 的应用（如 HeartBeatQuest 等）。

## Usage / 使用方法

### Method 1: Interactive Mode (Recommended) / 交互式模式（推荐）

Just double-click `miband-heart-rate.exe`, and answer a few questions in the terminal.

直接双击 `miband-heart-rate.exe`，对于想要作为 OBS 浏览器源的用户直接回车两次：
- 是否启用 OSC 输出
- 接收 OSC 的目标设备的 IP 地址（如果启用 OSC）
- 其他配置选项

### Method 2: Command Line / 命令行模式

```bash
# HTTP only (OBS use) / 仅 HTTP（用于 OBS）
miband-heart-rate.exe

# With OSC output / 启用 OSC 输出
miband-heart-rate.exe --osc-enabled --osc-ip 192.168.1.50

# Show all options / 查看所有选项
miband-heart-rate.exe --help
```

## Supported Platform

I use `bluest` crate. I copy its words below.

> Bluest is a cross-platform Bluetooth Low Energy (BLE) library for Rust. It currently supports Windows (version 10 and later), MacOS/iOS, and Linux. Android support is planned.

So it supported:

- Windows 10/11
- MacOS/iOS
- Linux

## Supported MiBands

MiBand 10 小米手环 10

Tested on MiBand10/NFC.

## Use Cases / 使用场景

- **OBS 直播**: 在 OBS 中添加浏览器源，地址为 `http://127.0.0.1:3030`
- **BeatSaber Quest**: 启用 OSC 并输入 Quest 设备 IP 地址
- **VRChat 及其他应用**: 配置相应的 OSC 目标地址

## Configuration / 配置说明

Available options in interactive mode / 交互模式中可配置的选项：
- Enable/disable OSC output / 启用/禁用 OSC 输出
- OSC target device IP address / 接收 OSC 的目标设备的 IP 地址
- OSC port (default: 9000) / OSC 端口（默认：9000）
- OSC address path (default: /avatar/parameters/HR) / OSC 地址路径（默认：/avatar/parameters/HR）
- HTTP server port (default: 3030) / HTTP 服务器端口（默认：3030）

## Screenshot

![Alt text](doc/screenshot.png)
