#![cfg(all(feature = "websocket", not(target_arch = "wasm32")))]
use client::{
    Client, Frame, Message, msg,
    payload::CommittedHead,
    websocket::{self, Packet},
};
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;

#[tokio::test]
async fn native_websocket_round_trip() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let peer = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        let Packet::Binary(b) = ws.next().await.unwrap().unwrap() else {
            panic!()
        };
        let Frame { id, message } = Frame::decode(&b[4..]).unwrap();
        assert!(matches!(message, Message::Head(msg::Head::Request(_))));
        let response = Frame {
            id,
            message: msg::Head::Result(CommittedHead { seq: Some(7) }).into(),
        };
        ws.send(Packet::Binary(
            protocol::framing::chunks(response.encode().into())
                .unwrap()
                .next()
                .unwrap(),
        ))
        .await
        .unwrap();
        ws.close(None).await.unwrap();
    });
    let (socket, _) = websocket::connect_async(url).await.unwrap();
    let (client, driver) = Client::connect();
    let pump = tokio::spawn(websocket::drive(driver, socket, |_| {
        panic!("unexpected reverse request")
    }));
    assert_eq!(client.head().await.unwrap().seq, Some(7));
    pump.await.unwrap().unwrap();
    peer.await.unwrap();
}

#[tokio::test]
async fn websocket_connect_splits_requests_and_reassembles_replies() {
    use client::{
        Error,
        payload::{Credential, Failure, Reason},
        protocol::framing::{self, CHUNK},
    };

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/tunnel", listener.local_addr().unwrap());
    let peer = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        let mut decoder = framing::Decoder::default();
        let request = loop {
            let Packet::Binary(chunk) = ws.next().await.unwrap().unwrap() else {
                panic!()
            };
            if let Some(body) = decoder.push(chunk, framing::GUEST_LIMIT).unwrap() {
                break Frame::decode(&body).unwrap();
            }
        };
        assert!(
            matches!(request.message, Message::ResumeSession(msg::ResumeSession::Request(v))
                if v.secret == vec![5; 2 * CHUNK])
        );
        let response = Frame {
            id: request.id,
            message: msg::ResumeSession::Refused(Failure {
                reason: Reason::Denied,
                detail: "d".repeat(CHUNK * 3),
            })
            .into(),
        };
        for bytes in framing::chunks(response.encode().into()).unwrap() {
            ws.send(Packet::Binary(bytes)).await.unwrap();
        }
        ws.close(None).await.unwrap();
    });
    let (client, pump) = websocket::connect(&url).await.unwrap();
    let task = tokio::spawn(pump);
    let result = client
        .resume_session(Credential {
            secret: vec![5; 2 * CHUNK],
        })
        .await;
    assert!(matches!(result, Err(Error::Refused(f)) if f.detail.len() == CHUNK * 3));
    task.await.unwrap().unwrap();
    peer.await.unwrap();
}

#[tokio::test]
async fn public_socket_rejects_reverse_requests_and_incomplete_messages() {
    use client::{Error, ExchangeId, payload::DeploymentVersion, websocket::TransportError};
    use tokio_tungstenite::{WebSocketStream, tungstenite::protocol::Role};
    let reverse = Frame {
        id: ExchangeId(2),
        message: msg::ClusterPrepareOutput::Request(DeploymentVersion {
            deployment_id: 2,
            version: 1,
        })
        .into(),
    };
    let first_chunk = |frame: Vec<u8>| {
        protocol::framing::chunks(frame.into())
            .unwrap()
            .next()
            .unwrap()
    };
    for (bytes, expected) in [
        (
            first_chunk(reverse.encode()),
            protocol::Error::WrongInitiator,
        ),
        (
            first_chunk(vec![0; protocol::framing::CHUNK]),
            protocol::Error::Malformed,
        ),
    ] {
        let (a, b) = tokio::io::duplex(32 * 1024);
        let mut peer = WebSocketStream::from_raw_socket(a, Role::Server, None).await;
        let socket = WebSocketStream::from_raw_socket(b, Role::Client, None).await;
        let (client, pump) = websocket::attach(socket);
        peer.send(Packet::Binary(bytes)).await.unwrap();
        peer.close(None).await.unwrap();
        assert!(
            matches!(pump.await, Err(TransportError::Client(Error::Protocol(e))) if e == expected)
        );
        assert_eq!(client.head().await, Err(Error::Disconnected));
    }
}

#[tokio::test]
async fn closing_a_stalled_socket_releases_outstanding_calls() {
    use client::{Error, payload::Credential};
    use tokio::io::AsyncReadExt;
    use tokio_tungstenite::{WebSocketStream, tungstenite::protocol::Role};
    let (mut peer, socket) = tokio::io::duplex(16);
    let socket = WebSocketStream::from_raw_socket(socket, Role::Client, None).await;
    let (client, pump) = websocket::attach(socket);
    let task = tokio::spawn(pump);
    let request = tokio::spawn({
        let client = client.clone();
        async move {
            client
                .resume_session(Credential {
                    secret: vec![7; 4096],
                })
                .await
        }
    });
    peer.read_u8().await.unwrap();
    client.close();
    tokio::time::timeout(std::time::Duration::from_secs(2), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(request.await.unwrap(), Err(Error::Disconnected));
}
