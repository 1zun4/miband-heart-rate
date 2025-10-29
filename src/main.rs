use std::error::Error;
use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;

use bluest::{btuuid::bluetooth_uuid_from_u16, Adapter, Device, Uuid};
use clap::Parser;
use dialoguer::{theme::ColorfulTheme, Confirm, Input};
use futures_lite::stream::StreamExt;
use rosc::{encoder, OscMessage, OscPacket, OscType};
use serde::Serialize;
use tokio::sync::watch::{self, Receiver, Sender};
use warp::Filter;

const HRS_UUID: Uuid = bluetooth_uuid_from_u16(0x180D);
const HRM_UUID: Uuid = bluetooth_uuid_from_u16(0x2A37);

/// MiBand Heart Rate Monitor with OSC support
#[derive(Parser, Debug, Clone)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Enable OSC output
    #[arg(long, default_value_t = false)]
    osc_enabled: bool,

    /// OSC target IP address (e.g., Quest device IP)
    #[arg(long, default_value = "192.168.1.100")]
    osc_ip: String,

    /// OSC target port
    #[arg(long, default_value_t = 9000)]
    osc_port: u16,

    /// OSC address path
    #[arg(long, default_value = "/avatar/parameters/HR")]
    osc_address: String,

    /// HTTP server port
    #[arg(long, default_value_t = 3030)]
    http_port: u16,
}

/// Interactive configuration wizard
fn interactive_config() -> Args {
    println!("\n=== MiBand Heart Rate Monitor - Configuration ===\n");
    
    // Ask about OSC
    let osc_enabled = Confirm::with_theme(&ColorfulTheme::default())
        .with_prompt("Enable OSC output to send heart rate data?")
        .default(false)
        .interact()
        .unwrap_or(false);
    
    let mut args = Args {
        osc_enabled,
        osc_ip: String::from("192.168.1.100"),
        osc_port: 9000,
        osc_address: String::from("/avatar/parameters/HR"),
        http_port: 3030,
    };
    
    if osc_enabled {
        println!("\n--- OSC Configuration ---");
        
        args.osc_ip = Input::with_theme(&ColorfulTheme::default())
            .with_prompt("Enter OSC target device IP address (e.g., Quest device IP)")
            .default(String::from("192.168.1.100"))
            .interact_text()
            .unwrap_or(String::from("192.168.1.100"));
        
        args.osc_port = Input::with_theme(&ColorfulTheme::default())
            .with_prompt("Enter OSC port")
            .default(9000)
            .interact_text()
            .unwrap_or(9000);
        
        let custom_address = Confirm::with_theme(&ColorfulTheme::default())
            .with_prompt("Use custom OSC address? (default: /avatar/parameters/HR)")
            .default(false)
            .interact()
            .unwrap_or(false);
        
        if custom_address {
            args.osc_address = Input::with_theme(&ColorfulTheme::default())
                .with_prompt("Enter OSC address")
                .default(String::from("/avatar/parameters/HR"))
                .interact_text()
                .unwrap_or(String::from("/avatar/parameters/HR"));
        }
    }
    
    // Ask about HTTP port
    let custom_http = Confirm::with_theme(&ColorfulTheme::default())
        .with_prompt("Use custom HTTP port? (default: 3030)")
        .default(false)
        .interact()
        .unwrap_or(false);
    
    if custom_http {
        args.http_port = Input::with_theme(&ColorfulTheme::default())
            .with_prompt("Enter HTTP server port")
            .default(3030)
            .interact_text()
            .unwrap_or(3030);
    }
    
    println!("\n==============================================\n");
    args
}

#[tokio::main]
async fn main() {
    // Check if running with command line arguments
    let has_cli_args = std::env::args().len() > 1;
    
    let args = if has_cli_args {
        // Use command line arguments
        Args::parse()
    } else {
        // Use interactive configuration
        interactive_config()
    };
    
    let args = Arc::new(args);
    
    println!("=== MiBand Heart Rate Monitor ===");
    println!("HTTP Server: http://127.0.0.1:{}", args.http_port);
    if args.osc_enabled {
        println!("OSC Output: ENABLED");
        println!("  Target: {}:{}", args.osc_ip, args.osc_port);
        println!("  Address: {}", args.osc_address);
    } else {
        println!("OSC Output: DISABLED");
    }
    println!("==================================\n");

    let (tx, rx) = watch::channel(HeartRate {
        value: 0,
        sensor_contact: None,
    });
    
    let args_scanner = args.clone();
    let args_server = args.clone();
    
    let result = tokio::join!(
        ble_scanner(tx, args_scanner), 
        web_server(rx, args_server)
    );
    println!("{result:?}");
}

#[derive(Serialize)]
struct HeartRate {
    value: u16,
    sensor_contact: Option<bool>,
}

/// Send heart rate data via OSC protocol
fn send_osc_heartrate(heart_rate: u16, args: &Args) {
    if !args.osc_enabled {
        return;
    }

    if let Ok(socket) = UdpSocket::bind("0.0.0.0:0") {
        let target = format!("{}:{}", args.osc_ip, args.osc_port);
        
        let msg = OscMessage {
            addr: args.osc_address.clone(),
            args: vec![OscType::Int(heart_rate as i32)],
        };
        
        let packet = OscPacket::Message(msg);
        if let Ok(encoded) = encoder::encode(&packet) {
            if socket.send_to(&encoded, &target).is_ok() {
                println!("OSC sent: HR={} to {}", heart_rate, target);
            }
        }
    }
}

async fn web_server(rx: Receiver<HeartRate>, args: Arc<Args>) -> Result<(), Box<dyn Error>> {
    let root = warp::path::end().map(|| warp::reply::html(include_str!("../web/index.html")));
    let heartrate = warp::path!("heartrate").then(move || {
        let mut rx = rx.clone();
        async move {
            drop(rx.borrow_and_update());
            rx.changed().await.unwrap();
            warp::reply::json(&rx.borrow().value)
        }
    });

    let socket_addr: SocketAddr = ([127, 0, 0, 1], args.http_port).into();
    println!("Start listening at http://{socket_addr:?}");

    warp::serve(warp::get().and(root).or(heartrate))
        .run(socket_addr)
        .await;
    Err("Server stopped".into())
}

async fn ble_scanner(tx: Sender<HeartRate>, args: Arc<Args>) -> Result<(), Box<dyn Error>> {
    let adapter = Adapter::default()
        .await
        .ok_or("Bluetooth adapter not found")
        .unwrap();
    adapter.wait_available().await.unwrap();

    loop {
        let device = {
            let connected_heart_rate_devices =
                adapter.connected_devices_with_services(&[HRS_UUID]).await?;
            if let Some(device) = connected_heart_rate_devices.into_iter().next() {
                device
            } else {
                println!("Starting scan");
                let mut scan = adapter.discover_devices(&[HRS_UUID]).await?;

                println!("Scan started");
                let device = scan.next().await.unwrap()?;

                println!("Found Device: [{}] {:?}", device, device.name_async().await);
                device
            }
        };

        if let Err(err) = handle_device(&adapter, &device, &tx, &args).await {
            println!("Connection error: {err:?}");
        }
    }
}

async fn handle_device(
    adapter: &Adapter,
    device: &Device,
    tx: &Sender<HeartRate>,
    args: &Args,
) -> Result<(), Box<dyn Error>> {
    // Connect
    if !device.is_connected().await {
        println!("Connecting device: {}", device.id());
        adapter.connect_device(&device).await?;
    }

    // Discover services
    let heart_rate_services = device.discover_services_with_uuid(HRS_UUID).await?;
    let heart_rate_service = heart_rate_services
        .first()
        .ok_or("Device should has one heart rate service at least")?;

    // Discover
    let heart_rate_measurements = heart_rate_service
        .discover_characteristics_with_uuid(HRM_UUID)
        .await?;
    let heart_rate_measurement = heart_rate_measurements
        .first()
        .ok_or("HeartRateService should has one heart rate measurement characteristic at least")?;

    let mut updates = heart_rate_measurement.notify().await?;
    while let Some(Ok(heart_rate)) = updates.next().await {
        let flag = *heart_rate.get(0).ok_or("No flag")?;

        // Heart Rate Value Format
        let mut heart_rate_value = *heart_rate.get(1).ok_or("No heart rate u8")? as u16;
        if flag & 0b00001 != 0 {
            heart_rate_value |= (*heart_rate.get(2).ok_or("No heart rate u16")? as u16) << 8;
        }

        // Sensor Contact Supported
        let mut sensor_contact = None;
        if flag & 0b00100 != 0 {
            sensor_contact = Some(flag & 0b00010 != 0)
        }
        println!("HeartRateValue: {heart_rate_value}, SensorContactDetected: {sensor_contact:?}");
        
        // Send OSC data
        send_osc_heartrate(heart_rate_value, args);
        
        tx.send(HeartRate {
            value: heart_rate_value,
            sensor_contact,
        })?;
    }
    Err("No longer heart rate notify".into())
}
