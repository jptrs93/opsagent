use datamodel::{
    Record,
    block::AuthorKind,
    entities::core::*,
    materialised::{Acceptance, Authorship, AuthorshipSession, WriteMetadata},
    operations::{Entity, EntityType},
    partitions,
    projections::{NodeIngress, Wrapper},
    wire::CoreStateLeafValue,
};

#[test]
fn publication_round_trips_independently_of_its_target() {
    let route = |prefix: &str, port| HttpsRoute {
        path_prefix: prefix.to_owned(),
        target: IngressTarget {
            deployment_id: 27,
            container_port: Port(port),
        },
        strip_prefix: prefix != "/",
        backend_protocol: HttpBackendProtocol::Http1,
        max_request_body_bytes: None,
        flush_interval_ms: Some(PositiveU32(50)),
    };
    let ingress = Ingress {
        id: 4,
        hostname: Hostname("www.example.org".into()),
        listen: vec![],
        config: IngressConfig::HttpsConfig(HttpsConfig {
            cert_source: Some(HttpsConfigCertSource::SecretCertSource(SecretCertSource {
                secret: SecretRef {
                    secret_id: 7,
                    version: PositiveU32(3),
                },
            })),
            routes: vec![route("/", 8000), route("/api", 8001)],
        }),
    };
    let ty = EntityType::Ingress as u32;
    let bytes = ingress.encoded();
    let (hidden, public) = partitions::split(ty, &bytes).unwrap();
    assert!(hidden.is_empty());
    assert_eq!(bytes, public);
    assert_eq!(Entity::decode(ty, public), Ok(ingress.clone().into()));

    let worker = NodeIngress {
        ingress: ingress.clone(),
        version: 2,
    };
    assert_eq!(NodeIngress::decode(&worker.encoded()), Ok(worker));

    let viewer = CoreStateLeafValue::IngressWrapper(Wrapper {
        metadata: WriteMetadata {
            acceptance: Acceptance {
                block_seq: 20,
                write_seq: 15,
                time: 101,
            },
            authorship: Authorship {
                author_kind: AuthorKind::User,
                author: 1,
                session: Some(AuthorshipSession::UserSessionId(1)),
                version: PositiveU32(2),
                time: 100,
            },
        },
        value: ingress,
    });
    assert_eq!(CoreStateLeafValue::decode(&viewer.encoded()), Ok(viewer));
}
