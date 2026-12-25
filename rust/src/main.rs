// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::Ordering;

use aliastry::ai::{self, Principal};
use aliastry::broker::loopback_host;
use aliastry::pages::identity_app;
use aliastry::{migrate_legacy, BrokerError, Clock, IdentityBroker};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "aliastry", about = "Aliastry (research use only)")]
struct Cli {
    #[arg(long, env = "ALIASTRY_DATABASE", default_value = "aliastry.sqlite3")]
    database: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 8080)]
        port: u16,
        #[arg(long)]
        tls_cert: Option<PathBuf>,
        #[arg(long)]
        tls_key: Option<PathBuf>,
        #[arg(long, default_value_t = false)]
        behind_tls_proxy: bool,
    },
    CreateToken {
        #[arg(long)]
        actor: String,
        #[arg(long, default_value = "read")]
        role: String,
    },
    RevokeToken {
        token_id: i64,
    },
    ListTokens,
    MigrateLegacy {
        #[arg(long = "from")]
        source: PathBuf,
        #[arg(long = "to")]
        target: PathBuf,
    },
    Ui {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 8090)]
        port: u16,
        #[arg(long)]
        tls_cert: Option<PathBuf>,
        #[arg(long)]
        tls_key: Option<PathBuf>,
        #[arg(long, default_value_t = false)]
        behind_tls_proxy: bool,
        #[arg(long = "allowed-host")]
        allowed_host: Vec<String>,
    },
    GenerateSsnKey,
    Ai {
        #[command(subcommand)]
        command: AiCommand,
    },
}

#[derive(Subcommand)]
enum AiCommand {
    Mcp {
        #[arg(long, default_value = "stdio")]
        transport: String,
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 8766)]
        port: u16,
        #[arg(long, default_value_t = false)]
        allow_remote_bind: bool,
    },
    Web {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 8765)]
        port: u16,
        #[arg(long, default_value_t = false)]
        allow_remote_bind: bool,
    },
    Tools,
    HashToken {
        #[arg(long)]
        principal: String,
        #[arg(long, default_value = "viewer")]
        role: String,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::from(2)
        }
    }
}

async fn run() -> Result<u8, BrokerError> {
    let cli = Cli::parse();
    if let Command::Ai { command } = &cli.command {
        return ai_main(&cli.database, command).await;
    }
    if matches!(cli.command, Command::GenerateSsnKey) {
        println!("{}", aliastry::util::token_urlsafe(48));
        return Ok(0);
    }
    let key = load_key()?;
    match cli.command {
        Command::MigrateLegacy { source, target } => {
            let key =
                key.ok_or_else(|| BrokerError::bad("an SSN key is required for migration"))?;
            let result = migrate_legacy(&source, &target, key, "cli").await?;
            println!("{}", aliastry::util::py_dumps(&result));
            Ok(0)
        }
        Command::Serve {
            host,
            port,
            tls_cert,
            tls_key,
            behind_tls_proxy,
        } => {
            check_bind(&host, tls_cert.as_ref(), tls_key.as_ref(), behind_tls_proxy)?;
            if key.is_none() {
                eprintln!(
                    "warning: no SSN key configured; requests containing an SSN will be rejected"
                );
            }
            let broker = IdentityBroker::open(&cli.database, key, Clock::system()).await?;
            let tls = tls_cert.is_some();
            let app = aliastry::httpapi::router(broker, tls || behind_tls_proxy);
            let scheme = if tls { "https" } else { "http" };
            println!("Aliastry listening on {scheme}://{host}:{port}");
            serve(app, &host, port, tls_cert, tls_key).await?;
            Ok(0)
        }
        Command::CreateToken { actor, role } => {
            let broker = IdentityBroker::open(&cli.database, key, Clock::system()).await?;
            println!("{}", broker.create_token(&actor, &role).await?);
            Ok(0)
        }
        Command::RevokeToken { token_id } => {
            let broker = IdentityBroker::open(&cli.database, key, Clock::system()).await?;
            broker.revoke_token(token_id).await?;
            println!("revoked token {token_id}");
            Ok(0)
        }
        Command::ListTokens => {
            let broker = IdentityBroker::open(&cli.database, key, Clock::system()).await?;
            let tokens = broker.list_tokens().await?;
            println!(
                "{}",
                serde_json::to_string_pretty(&tokens).map_err(|_| BrokerError::Internal)?
            );
            Ok(0)
        }
        Command::Ui {
            host,
            port,
            tls_cert,
            tls_key,
            behind_tls_proxy,
            allowed_host,
        } => {
            check_bind(&host, tls_cert.as_ref(), tls_key.as_ref(), behind_tls_proxy)?;
            let broker = IdentityBroker::open(&cli.database, key, Clock::system()).await?;
            let app = identity_app(broker);
            {
                let mut hosts = app.allowed_hosts.lock().expect("hosts");
                if !allowed_host.is_empty() {
                    for host_name in &allowed_host {
                        hosts.insert(host_name.to_ascii_lowercase());
                    }
                }
                if !loopback_host(&host)
                    && hosts.len() == aliastry::webui::loopback_hosts().len()
                    && hosts
                        .iter()
                        .all(|h| aliastry::webui::loopback_hosts().contains(h))
                {
                    return Err(BrokerError::Msg(
                        "binding beyond loopback requires --allowed-host for the public host name"
                            .into(),
                    ));
                }
            }
            let tls_on = tls_cert.is_some() || behind_tls_proxy;
            app.tls.store(tls_on, Ordering::Relaxed);
            let scheme = if tls_cert.is_some() { "https" } else { "http" };
            println!("Aliastry web UI on {scheme}://{host}:{port}/ (Ctrl+C to stop)");
            serve(app.router(), &host, port, tls_cert, tls_key).await?;
            Ok(0)
        }
        Command::GenerateSsnKey | Command::Ai { .. } => Ok(0),
    }
}

async fn ai_main(database: &PathBuf, command: &AiCommand) -> Result<u8, BrokerError> {
    let env = std::env::vars().collect::<HashMap<_, _>>();
    if !ai::ai_enabled(&env) {
        eprintln!("aliastry: {}", ai::disabled_message());
        return Ok(3);
    }
    match command {
        AiCommand::HashToken { principal, role } => {
            if role != "viewer" && role != "analyst" {
                return Err(BrokerError::bad("role must be viewer or analyst"));
            }
            let token = aliastry::util::token_urlsafe(32);
            let digest = aliastry::util::sha256_hex(token.as_bytes());
            println!("token (give to the user once; it is not stored): {token}");
            println!("REPO_AI_TOKENS entry: {principal}:{role}:{digest}");
            Ok(0)
        }
        AiCommand::Tools => {
            let key = load_key()?;
            let broker = IdentityBroker::open(database, key, Clock::system()).await?;
            let runtime = ai::build_runtime(&broker, &env).map_err(BrokerError::Msg)?;
            let principal = Principal {
                id: "local".into(),
                role: "analyst".into(),
                channel: "cli".into(),
            };
            for tool in runtime.registry.available(&principal) {
                println!(
                    "{}",
                    aliastry::util::py_dumps(&serde_json::json!({
                        "name": tool.name,
                        "min_role": tool.min_role,
                        "description": tool.description,
                    }))
                );
            }
            Ok(0)
        }
        AiCommand::Web {
            host,
            port,
            allow_remote_bind,
        }
        | AiCommand::Mcp {
            host,
            port,
            allow_remote_bind,
            ..
        } => {
            if !loopback_host(host) && !allow_remote_bind {
                return Err(BrokerError::Msg(
                    "refusing to bind the AI layer to a non-loopback address; pass --allow-remote-bind".into(),
                ));
            }
            let key = load_key()?;
            let broker = IdentityBroker::open(database, key, Clock::system()).await?;
            let runtime =
                std::sync::Arc::new(ai::build_runtime(&broker, &env).map_err(BrokerError::Msg)?);
            let app = ai::ai_router(runtime).map_err(BrokerError::Msg)?;
            println!("aliastry AI on http://{host}:{port} (advisory, read-only)");
            serve(app, host, *port, None, None).await?;
            Ok(0)
        }
    }
}

fn load_key() -> Result<Option<Vec<u8>>, BrokerError> {
    if let Ok(path) = std::env::var("ALIASTRY_SSN_KEY_FILE") {
        let bytes = std::fs::read(&path)
            .map_err(|_| BrokerError::Msg("unable to read SSN key file".into()))?;
        return Ok(Some(trim_ascii_ws(&bytes)));
    }
    if let Ok(value) = std::env::var("ALIASTRY_SSN_KEY") {
        if !value.is_empty() {
            return Ok(Some(value.into_bytes()));
        }
    }
    Ok(None)
}

fn trim_ascii_ws(bytes: &[u8]) -> Vec<u8> {
    let start = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let end = bytes
        .iter()
        .rposition(|b| !b.is_ascii_whitespace())
        .map(|i| i + 1)
        .unwrap_or(start);
    bytes[start..end].to_vec()
}

fn check_bind(
    host: &str,
    cert: Option<&PathBuf>,
    key: Option<&PathBuf>,
    behind: bool,
) -> Result<(), BrokerError> {
    if cert.is_some() != key.is_some() {
        return Err(BrokerError::bad(
            "--tls-cert and --tls-key must be given together",
        ));
    }
    if !loopback_host(host) && cert.is_none() && !behind {
        return Err(BrokerError::bad(
            "binding beyond loopback requires --tls-cert/--tls-key or --behind-tls-proxy",
        ));
    }
    Ok(())
}

async fn serve(
    app: axum::Router,
    host: &str,
    port: u16,
    cert: Option<PathBuf>,
    key: Option<PathBuf>,
) -> Result<(), BrokerError> {
    let addr: SocketAddr = format!("{host}:{port}")
        .parse()
        .map_err(|_| BrokerError::Msg("invalid bind address".into()))?;
    if let (Some(cert), Some(key)) = (cert, key) {
        let config = axum_server::tls_rustls::RustlsConfig::from_pem_file(cert, key)
            .await
            .map_err(|_| BrokerError::Msg("unable to load TLS certificate".into()))?;
        axum_server::bind_rustls(addr, config)
            .serve(app.into_make_service())
            .await
            .map_err(|_| BrokerError::Msg("server stopped".into()))?;
    } else {
        let listener = tokio::net::TcpListener::bind(addr)
            .await
            .map_err(|_| BrokerError::Msg("unable to bind".into()))?;
        axum::serve(listener, app)
            .await
            .map_err(|_| BrokerError::Msg("server stopped".into()))?;
    }
    Ok(())
}
