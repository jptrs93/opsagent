use protocol::{Error, ExchangeId, Exchanges, Frame, Message, Peer::*, msg::*, payload::*};

fn frame(id: u64, message: impl Into<Message>) -> Frame {
    Frame {
        id: ExchangeId(id),
        message: message.into(),
    }
}

#[test]
fn head_bytes_and_boundary_checks() {
    let f = frame(1, Head::Request(Empty {}));
    assert_eq!(f.encode(), [1, 129, 128, 4, 2, 10, 0]);
    assert_eq!(Frame::decode(&f.encode()), Ok(f));
    for bytes in [
        &[1, 129, 128, 4, 2, 10, 0, 0][..], // trailing bytes
        &[1, 129, 128, 4, 2, 10],           // incomplete
        &[1, 129, 128, 4, 2, 34, 0],        // unknown tag
        &[1, 129, 128, 4, 4, 10, 0, 10, 0], // more than one message
        &[129, 0, 129, 128, 4, 2, 10, 0],   // overlong ID
    ] {
        assert_eq!(Frame::decode(bytes), Err(Error::Malformed));
    }
    assert_eq!(
        Frame::decode(&[1, 129, 128, 128, 128, 8, 2, 10, 0]),
        Err(Error::UnknownOperation)
    );
}

#[test]
fn live_ids_are_scoped_and_stopping_allows_in_flight_messages() {
    let mut x = Exchanges::default();
    let open = frame(1, Subscribe::Request(Follow { series: None }));
    x.advance(Client, &open).unwrap();
    assert_eq!(x.advance(Client, &open), Err(Error::UnexpectedMessage));
    assert_eq!(
        x.advance(Server, &frame(1, Head::Result(CommittedHead { seq: None }))),
        Err(Error::UnexpectedMessage)
    );
    assert_eq!(
        x.advance(Client, &frame(2, Head::Request(Empty {}))),
        Err(Error::WrongInitiator)
    );
    assert_eq!(
        x.advance(Client, &frame(1, Subscribe::Stop(Empty {}))),
        Err(Error::UnexpectedMessage)
    );
    x.advance(
        Server,
        &frame(1, Subscribe::Subscribed(CommittedHead { seq: Some(42) })),
    )
    .unwrap();
    x.advance(Client, &frame(1, Subscribe::Stop(Empty {})))
        .unwrap();
    x.advance(Server, &frame(1, Subscribe::Committed(43)))
        .unwrap();
    x.advance(Server, &frame(1, Subscribe::Stopped(Empty {})))
        .unwrap();
    assert_eq!(x.operation(ExchangeId(1)), None);
    x.advance(Client, &open).unwrap();
}

#[test]
fn absent_credentials_and_metric_gaps_are_values() {
    let samples = MetricResultsRange {
        start: -1,
        step_ms: 100,
        buckets: 3,
        series: vec![Series {
            source: MetricSource::default(),
            field: "cpu".into(),
            kind: 3,
            values: vec![Some(0.0), None, Some(1.5)],
        }],
        scanned_rows: 4,
        took_ms: 2,
    };
    for f in [
        frame(1, GithubCredentials::Result(None)),
        frame(
            1,
            GithubCredentials::Result(Some(RepositoryCredential {
                token: String::new(),
                changed_at: 0,
            })),
        ),
        frame(
            2,
            QueryMetrics::Result(MetricResults {
                data: MetricResultsData::Range(samples),
                warnings: vec![],
            }),
        ),
    ] {
        assert_eq!(Frame::decode(&f.encode()).unwrap(), f);
    }
}
