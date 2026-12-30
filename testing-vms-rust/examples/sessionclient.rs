//! The extended VM workload gets instance credentials from its Unix socket.
//! Playwright reuses this executable in check mode before and after a stop.
use base64::{Engine, engine::general_purpose::STANDARD};
use client::{Client, Error, files, payload as p, viewer::Viewer};
use datamodel::{
    entities::core::{FileName, ServiceAccountRef, SpaceNumber},
    operations::EntityType,
    wire::{CoreStateLeafValue as Leaf, OperationErrorRejection},
};
use std::{
    env,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    net::TcpStream,
    time::{Instant, sleep, sleep_until, timeout},
};
use tokio_rustls::rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, pem::PemObject},
};
use tokio_tungstenite::{Connector, client_async_tls_with_config};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

async fn connect(origin: &str) -> Result<Client> {
    let url = reqwest::Url::parse(origin)?;
    let host = url.host_str().ok_or("missing API host")?;
    let port = url.port_or_known_default().ok_or("missing API port")?;
    let addr = env::var("SESSION_API_ADDR").unwrap_or_else(|_| format!("{host}:{port}"));
    let stream = TcpStream::connect(addr).await?;
    let (scheme, connector) = match url.scheme() {
        "https" => {
            let ca = STANDARD.decode(env::var("SESSION_API_CA_B64")?)?;
            let mut roots = RootCertStore::empty();
            for cert in CertificateDer::pem_slice_iter(&ca) {
                roots.add(cert?)?;
            }
            #[expect(deprecated, reason = "the test uses the client's ring provider")]
            let config = ClientConfig::builder_with_provider(Arc::new(
                tokio_rustls::rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth();
            ("wss", Connector::Rustls(Arc::new(config)))
        }
        "http" if host == "127.0.0.1" => ("ws", Connector::Plain),
        _ => return Err("expected HTTPS or a loopback test listener".into()),
    };
    let (socket, _) = client_async_tls_with_config(
        format!("{scheme}://{host}:{port}/tunnel"),
        stream,
        None,
        Some(connector),
    )
    .await?;
    let (client, driver) = client::websocket::attach(socket);
    tokio::spawn(driver);
    Ok(client)
}

async fn check(origin: &str) -> Result {
    let mut token = String::new();
    std::io::stdin().read_line(&mut token)?;
    let client = connect(origin).await?;
    let login = client
        .resume_session(p::Credential {
            secret: token.trim().as_bytes().to_vec(),
        })
        .await;
    match login {
        Err(Error::Refused(p::Failure {
            reason: p::Reason::Denied,
            ..
        })) => println!("denied"),
        Ok(info)
            if matches!(
                info.kind,
                p::SessionKind::Instance | p::SessionKind::ClusterInstance
            ) =>
        {
            client.state_snapshot().await?;
            if !matches!(
                client.account().await,
                Err(Error::Refused(p::Failure {
                    reason: p::Reason::Denied,
                    ..
                }))
            ) {
                return Err("instance must be refused a user account read".into());
            }
            println!("active");
        }
        Ok(_) => return Err("expected an instance session".into()),
        Err(e) => return Err(e.into()),
    }
    Ok(())
}

async fn run(origin: &str) -> Result {
    let socket = env::var("OPENDEPLOY_SESSION_SOCK_PATH")?;
    let name = env::var("SESSION_VALUE_NAME")?;
    let period = Duration::from_secs(env::var("SESSION_RENEW_SECONDS")?.parse()?);
    let mut count = 0;
    loop {
        let session = match client::workload::Session::request(&socket).await {
            Ok(session) => session,
            Err(err) => {
                eprintln!("Instance session failed: {err}");
                sleep(Duration::from_secs(5)).await;
                continue;
            }
        };
        let token = session.credential();
        let client = connect(origin).await?;
        let info = client.resume_session(token.clone()).await?;
        let view = Viewer::snapshot(client.state_snapshot().await?)
            .map_err(|_| "invalid service account state")?;
        let (account, space_id) = match info.kind {
            p::SessionKind::Instance => {
                let Some(Leaf::SpaceServiceAccountWrapper(account)) =
                    view.latest(EntityType::SpaceServiceAccount, info.principal_id)
                else {
                    return Err("space account missing".into());
                };
                (
                    ServiceAccountRef::space(account.value.id),
                    account.value.space_id,
                )
            }
            p::SessionKind::ClusterInstance => {
                let Some(Leaf::ClusterServiceAccountWrapper(account)) =
                    view.latest(EntityType::ClusterServiceAccount, info.principal_id)
                else {
                    return Err("cluster account missing".into());
                };
                // Cluster accounts have no implicit space for the test value.
                (
                    ServiceAccountRef::cluster(account.value.id),
                    SpaceNumber(env::var("SESSION_SPACE_ID")?.parse()?),
                )
            }
            _ => return Err("expected instance session".into()),
        };
        if session.grant().service_account != account {
            return Err("account differs from the instance grant".into());
        }
        count += 1;
        println!("sessionclient session result=granted n={count} origin={origin}");
        if env::var("SESSION_PRINT_TOKEN").as_deref() == Ok("true") {
            println!(
                "sessionclient session token={} n={count}",
                std::str::from_utf8(&token.secret)?
            );
        }
        let renew = Instant::now() + period;
        let mut announced = false;
        while Instant::now() < renew {
            let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
            let mutations = files::create_plain_value(
                space_id,
                FileName(name.clone()),
                None,
                "created by the instance".into(),
            );
            let write = session.write(
                &info,
                datamodel::operation_id::client::ENTITY_WRITES,
                now,
                mutations,
            )?;
            let result = match client.entity_writes(write).await {
                Ok(_) => "made",
                Err(Error::Rejected(rejection)) => match rejection.rejection {
                    OperationErrorRejection::LawViolations(_) => "refused class=laws",
                    OperationErrorRejection::AccessRejection(_) => "refused class=access",
                    other => return Err(format!("unexpected write refusal {other:?}").into()),
                },
                Err(error) => return Err(error.into()),
            };
            if !announced || result != "refused class=access" {
                println!("sessionclient write result={result} value={name} n={count}");
                announced = true;
            }
            if result != "refused class=access" {
                break;
            }
            sleep(Duration::from_secs(3)).await;
        }
        sleep_until(renew).await;
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result {
    let origin = env::var("SESSION_API_ORIGIN")?;
    if env::args().nth(1).as_deref() == Some("check") {
        return timeout(Duration::from_secs(20), check(&origin)).await?;
    }
    run(&origin).await
}
