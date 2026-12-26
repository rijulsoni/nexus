use nexus_platform::preflight;
use std::{env, process::ExitCode};

const HELP: &str = "NEXUS · local device connectivity\n\nUsage: nexus doctor\n  Report local permissions without requesting access.\n       nexus loopback\n  Run 100 diagnostic pings between temporary local QUIC peers.\n       nexus identity init|show\n  Store or display this device identity.\n       nexus identity export <file>\n  Export the public certificate.\n       nexus trust add <file> <fingerprint>|list|revoke <fingerprint>\n  Manage explicitly verified peers.\n       nexus pair listen <port> <expected-fingerprint>\n       nexus pair connect <host:port> <expected-fingerprint>\n  Compare identity on both screens and approve pairing.\n       nexus session listen <port>|ping <host:port> <fingerprint>\n  Run authenticated diagnostic sessions.\n       nexus session watch <host:port> <fingerprint>\n  Stay connected and reconnect automatically until stopped.\n       nexus config set-name <name>|show\n  Save or show this device display name.\n       nexus listen <name>\n  Advertise a temporary untrusted discovery endpoint.\n       nexus discover\n  Browse for nearby endpoints for five seconds.\n       nexus probe <host:port>\n  Check a manual endpoint address.";

fn doctor() {
    let p = preflight();
    println!(
        "NEXUS · local diagnostics\nPlatform: {} / {}",
        env::consts::OS,
        env::consts::ARCH
    );
    #[cfg(target_os = "linux")]
    println!(
        "Session: {}",
        match env::var("XDG_SESSION_TYPE").as_deref() {
            Ok("wayland") => "Wayland",
            Ok("x11") => "X11",
            _ => "unknown",
        }
    );
    println!(
        "Input monitoring: {}\nInput posting: {}\nScreen capture: {}",
        p.listen, p.post, p.screen
    );
    println!("Input delivery, media codecs and virtual devices: untested");
}

async fn interrupted() {
    let _ = tokio::signal::ctrl_c().await;
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => println!("{HELP}"),
        [arg] if arg == "--help" || arg == "-h" => println!("{HELP}"),
        [arg] if arg == "doctor" => doctor(),
        [arg, action] if arg == "identity" && (action == "init" || action == "show") => {
            let result = if action == "init" {
                nexus_transport::init_identity()
            } else {
                nexus_transport::identity_fingerprint()
            };
            match result {
                Ok(fingerprint) => println!("Device identity SHA-256: {fingerprint}"),
                Err(error) => {
                    eprintln!("Identity failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        [arg, action, name] if arg == "config" && action == "set-name" => {
            let result = (|| {
                let config = nexus_core::config::Config::new(name.to_string_lossy().into_owned())?;
                let path = nexus_core::config::default_path()?;
                nexus_core::config::save(&path, &config)?;
                Ok::<_, std::io::Error>(config)
            })();
            match result {
                Ok(config) => println!("Display name saved: {}", config.display_name),
                Err(error) => {
                    eprintln!("Configuration failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        [arg, action] if arg == "config" && action == "show" => {
            let result =
                nexus_core::config::default_path().and_then(|path| nexus_core::config::load(&path));
            match result {
                Ok(config) => println!("Display name: {}", config.display_name),
                Err(error) => {
                    eprintln!("Configuration failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        [arg, name] if arg == "listen" => {
            if let Err(error) =
                nexus_transport::discovery::listen(&name.to_string_lossy(), interrupted(), |port| {
                    println!("Untrusted discovery listening on UDP {port}. Press Ctrl+C to stop.")
                })
                .await
            {
                eprintln!("Listen failed: {error}");
                return ExitCode::FAILURE;
            }
        }
        [arg] if arg == "discover" => match nexus_transport::discovery::discover().await {
            Ok(peers) => {
                if peers.is_empty() {
                    println!("No untrusted endpoints found.");
                }
                for (name, addr) in peers {
                    println!("{name}  {addr}  untrusted");
                }
            }
            Err(error) => {
                eprintln!("Discovery failed: {error}");
                return ExitCode::FAILURE;
            }
        },
        [arg, address] if arg == "probe" => {
            let result = async {
                let addr = nexus_transport::discovery::resolve(&address.to_string_lossy())?;
                nexus_transport::discovery::probe(addr).await
            }
            .await;
            match result {
                Ok(true) => println!("Endpoint responded. Identity unverified."),
                Ok(false) => {
                    eprintln!("No response from endpoint.");
                    return ExitCode::FAILURE;
                }
                Err(error) => {
                    eprintln!("Probe failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        [arg, action, path] if arg == "identity" && action == "export" => {
            match nexus_transport::trust::export(std::path::Path::new(path)) {
                Ok(fingerprint) => println!("Public certificate exported. SHA-256: {fingerprint}"),
                Err(error) => {
                    eprintln!("Export failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        [arg, action, path, fingerprint] if arg == "trust" && action == "add" => {
            match nexus_transport::trust::add(
                std::path::Path::new(path),
                &fingerprint.to_string_lossy(),
            ) {
                Ok(actual) => println!("Trusted peer added: {actual}"),
                Err(error) => {
                    eprintln!("Trust import failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        [arg, action] if arg == "trust" && action == "list" => {
            match nexus_transport::trust::list() {
                Ok(peers) => {
                    for peer in peers {
                        println!("{peer}")
                    }
                }
                Err(error) => {
                    eprintln!("Trust list failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        [arg, action, fingerprint] if arg == "trust" && action == "revoke" => {
            match nexus_transport::trust::revoke(&fingerprint.to_string_lossy()) {
                Ok(()) => println!("Peer revoked. New requests are denied by active listeners."),
                Err(error) => {
                    eprintln!("Revocation failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        [arg, action, location, expected]
            if arg == "pair" && (action == "listen" || action == "connect") =>
        {
            let local = match nexus_transport::identity_fingerprint() {
                Ok(local) => local,
                Err(error) => {
                    eprintln!("Identity unavailable: {error}");
                    return ExitCode::FAILURE;
                }
            };
            println!("My fingerprint: {local}");
            println!("Check the other device's fingerprint through a separate channel.");
            let approve = |actual: String| async move {
                println!("Received peer fingerprint: {actual}");
                print!("Type APPROVE to trust this peer: ");
                use std::io::Write;
                let _ = std::io::stdout().flush();
                // A plain thread, so an unanswered prompt cannot hold up process exit.
                let (send, answer) = tokio::sync::oneshot::channel();
                std::thread::spawn(move || {
                    let mut line = String::new();
                    let read = std::io::stdin().read_line(&mut line).is_ok();
                    let _ = send.send(read && line.trim() == "APPROVE");
                });
                answer.await.unwrap_or(false)
            };
            let result = if action == "listen" {
                match location.to_string_lossy().parse::<u16>() {
                    Ok(port) => {
                        nexus_transport::pairing::listen(port, &expected.to_string_lossy(), approve)
                            .await
                    }
                    Err(error) => Err(Box::<dyn std::error::Error + Send + Sync>::from(error)),
                }
            } else {
                match nexus_transport::discovery::resolve(&location.to_string_lossy()) {
                    Ok(address) => {
                        nexus_transport::pairing::connect(
                            address,
                            &expected.to_string_lossy(),
                            approve,
                        )
                        .await
                    }
                    Err(error) => Err(Box::<dyn std::error::Error + Send + Sync>::from(error)),
                }
            };
            match result {
                Ok(peer) => println!("Pairing complete with {peer}"),
                Err(error) => {
                    eprintln!("Pairing failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        [arg, action, port] if arg == "session" && action == "listen" => {
            let result = async {
                let number = port.to_string_lossy().parse::<u16>()?;
                nexus_transport::listen_trusted(number, Default::default(), interrupted(), |port| {
                    println!("Authenticated diagnostic listener on UDP {port}")
                })
                .await
            }
            .await;
            if let Err(error) = result {
                eprintln!("Session listener failed: {error}");
                return ExitCode::FAILURE;
            }
        }
        [arg, action, address, fingerprint] if arg == "session" && action == "ping" => {
            let result = async {
                let addr = nexus_transport::discovery::resolve(&address.to_string_lossy())?;
                nexus_transport::ping_trusted(addr, &fingerprint.to_string_lossy()).await
            }
            .await;
            match result {
                Ok(report) => println!(
                    "Authenticated QUIC: {} pings · p50 {:.3} ms · p95 {:.3} ms",
                    report.samples,
                    report.p50.as_secs_f64() * 1000.,
                    report.p95.as_secs_f64() * 1000.
                ),
                Err(error) => {
                    eprintln!("Session failed: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        [arg, action, address, fingerprint] if arg == "session" && action == "watch" => {
            use nexus_transport::session::{stay_connected, LinkState};
            println!("Staying connected. Press Ctrl+C to stop.");
            let address = address.to_string_lossy().into_owned();
            let resolve = || {
                let address = address.clone();
                async move {
                    let lookup = move || nexus_transport::discovery::resolve(&address);
                    Ok(tokio::task::spawn_blocking(lookup).await??.into())
                }
            };
            let mut live = false;
            let report = |state| match state {
                LinkState::Connecting => {}
                LinkState::Connected(rtt) => {
                    if !live {
                        println!("Connected, {:.2} ms round trip", rtt.as_secs_f64() * 1000.);
                    }
                    live = true;
                }
                LinkState::Waiting { reason, retry } => {
                    live = false;
                    println!("{reason}. Retrying in {:.0} s", retry.as_secs_f64());
                }
            };
            let fingerprint = fingerprint.to_string_lossy();
            if let Err(error) =
                stay_connected(&fingerprint, resolve, interrupted(), |_| {}, report).await
            {
                eprintln!("Session ended: {error}");
                return ExitCode::FAILURE;
            }
            println!("Stopped.");
        }
        [arg] if arg == "loopback" => match nexus_transport::loopback().await {
            Ok(report) => {
                println!("Loopback · QUIC · mutual TLS · temporary identities");
                println!(
                    "{} pings · p50 {:.3} ms · p95 {:.3} ms",
                    report.samples,
                    report.p50.as_secs_f64() * 1000.,
                    report.p95.as_secs_f64() * 1000.
                );
            }
            Err(error) => {
                eprintln!("Loopback failed: {error}");
                return ExitCode::FAILURE;
            }
        },
        _ => {
            eprintln!("{HELP}");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}
