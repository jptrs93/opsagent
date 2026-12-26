use datamodel::{
    codec,
    operation_id::{client, cluster},
};
use protocol::{
    Error, ExchangeId, Exchanges, Frame, Header, Message, Peer::*, msg::*, payload::*, tag,
};

fn frame(id: u64, message: impl Into<Message>) -> Frame {
    Frame {
        id: ExchangeId(id),
        message: message.into(),
    }
}

fn framed(id: u64, operation: u32, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    codec::put_varint(&mut out, id);
    codec::put_varint(&mut out, operation.into());
    codec::put_len_prefixed(&mut out, body);
    out
}

fn undecodable(id: u64, operation: u32, tag: u32) -> Vec<u8> {
    framed(id, operation, &[(tag << 3 | 2) as u8, 0xff, 0xff])
}

fn query() -> LogQuery {
    LogQuery {
        scope: WorkloadFilter {
            deployment_id: Some(12),
            node_id: None,
            version: None,
            instance_id: None,
            run: None,
            component: None,
        },
        time: TimeRange {
            start: None,
            end: None,
        },
        filters: vec![],
        limit: 0,
        histogram_buckets: 0,
        include_raw: false,
        newest_first: false,
        accept_compression: None,
    }
}

#[test]
fn the_header_is_read_without_the_message() {
    for f in [
        frame(1, Head::Request(Empty {})),
        frame(3, Subscribe::Committed(43)),
        frame(5, Subscribe::Stop(Empty {})),
        frame(2, GithubCredentials::Result(None)),
        frame(4, ClusterPrepareOutput::Chunk(vec![1, 2, 3])),
        frame(7, ChunksUploaded::Request(vec![])),
        frame(9, DeploymentLogs::Request(query())),
    ] {
        let bytes = f.encode();
        let (header, body) = Frame::split(&bytes).unwrap();
        assert_eq!(header, f.header());
        assert_eq!(header.decode(body), Ok(f));
    }
    let bytes = undecodable(1, cluster::QUERY_LOGS, tag::QueryLogs::Result);
    assert_eq!(Frame::decode(&bytes), Err(Error::Malformed));
    assert_eq!(
        Frame::split(&bytes).unwrap().0,
        Header {
            id: ExchangeId(1),
            operation: cluster::QUERY_LOGS,
            tag: tag::QueryLogs::Result,
        }
    );
    assert_eq!(
        Frame::split(&framed(1, client::HEAD, &[])),
        Err(Error::Malformed)
    );
}

#[test]
fn a_message_its_sender_may_not_send_is_refused_from_the_header() {
    let mut x = Exchanges::default();
    x.advance(Client, &frame(1, DeploymentLogs::Request(query())))
        .unwrap();
    for (bytes, refusal) in [
        (
            undecodable(1, client::DEPLOYMENT_LOGS, tag::DeploymentLogs::Result),
            Error::UnexpectedMessage,
        ),
        (
            undecodable(3, client::DEPLOYMENT_LOGS, tag::DeploymentLogs::Result),
            Error::UnexpectedMessage,
        ),
        (
            undecodable(3, cluster::QUERY_LOGS, tag::QueryLogs::Result),
            Error::UnexpectedMessage,
        ),
        (
            undecodable(3, cluster::QUERY_METRICS, tag::QueryMetrics::Result),
            Error::UnexpectedMessage,
        ),
        (undecodable(3, client::HEAD, 9), Error::UnexpectedMessage),
        (
            undecodable(2, cluster::QUERY_LOGS, tag::QueryLogs::Result),
            Error::WrongInitiator,
        ),
        // Historical log entries may name this ID, but it has no live exchange.
        (
            undecodable(3, client::CREATE_AGENT_SESSION, 1),
            Error::UnknownOperation,
        ),
        (undecodable(3, u32::MAX, 1), Error::UnknownOperation),
    ] {
        let (header, _) = Frame::split(&bytes).unwrap();
        assert_eq!(x.admit(Client, header), Err(refusal));
        assert!(Frame::decode(&bytes).is_err());
    }
    assert_eq!(x.operation(ExchangeId(3)), None);
    x.advance(
        Server,
        &frame(1, DeploymentLogs::Result(LogResults::default())),
    )
    .unwrap();
    assert_eq!(x.operation(ExchangeId(1)), None);

    x.advance(Server, &frame(2, QueryLogs::Request(query())))
        .unwrap();
    let answer = frame(2, QueryLogs::Result(LogResults::default()));
    let (header, _) = Frame::split(&answer.encode()).unwrap();
    assert_eq!(x.admit(Client, header), Ok(()));
    assert_eq!(x.operation(ExchangeId(2)), None);
    assert_eq!(x.advance(Client, &answer), Err(Error::WrongInitiator));
}
