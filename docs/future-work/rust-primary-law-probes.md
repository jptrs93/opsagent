# Rust primary law probes

[Audit](rust-primary-law-audit.md) · [Register](rust-primary-law-register.md) · 14 December
2026

Each case starts with a separate MatDB,
[test setup](../../rust/crates/engine/src/integration/moves.rs#L8) and
[administrator session 7](../../rust/crates/engine/src/integration/permissions.rs#L65).
Fixtures seed the initial state. Every request under test goes through `Engine::submit` as
`EntityWrites`. Successful requests are committed with the test log. A failure to commit would
fail the test. No network, host bind, worker or real deployment is involved.

The primary is node 1. The default node policy permits placement. The domain policy permits
`example.org` for space 1. HTTP starts at `:8080`, HTTPS is disabled and the cluster listens
at `:9443`. The [deployment fixture](../../rust/crates/engine/src/tests.rs#L18) is stopped for
these cases. It starts as `web` in space 1 on node 1 with image `nginx` and workload version
`1`. Earlier writes within a case are visible in the same open block.

## Findings

Every case in this table committed. Each case in a grouped row ran independently. The
identifiers refer to the core module in the [register](rust-primary-law-register.md).

| Case | Proposed change | Rule |
|---|---|---|
| `host-root` | Mount host `/` read-only at `/data` | HostPath S15.1 directly forbids root. Also review R1.24 for protected subtree overlap. |
| `relative-path` | Use `relative` as the default volume path | C42.1 |
| `missing-listener` | Specify listener node 99 | R1.7 and C20.node_id existence |
| `host-ingress`, `host-forward` | Use host networking with HTTPS ingress or a TCP forward | C19.2, C19.1 |
| `bad-prefix`, `reserved-80` | Set HTTPS prefix to `relative` or passthrough host port to 80 | C50.1, C49.1 |
| `port-zero`, `inverted` | Forward host port 0 or set network policy TCP range 90–80 | S1.1, C25.1 |
| `port-cluster`, `web-reverse` | Forward TCP 9443 or first claim 9000 then move the cluster listener to 9000 | G2.4 in both directions |
| `web-disabled`, `web-invalid`, `web-equal` | Disable HTTP, set HTTP listen to `invalid`, or enable HTTPS on the HTTP address | C54.1–3 |
| `web-bool` | Pin the string `perhaps` as the HTTP enable flag | C55.1 |
| `rename-policy`, `delete-policy`, `change-builtin` | Rename, delete or clear the default node policy marker | R23.3–5 |
| `profile` | Specify exact SSH access with passwords disabled and no access groups | C57.2 |
| `empty-image`, `empty-arg` | Set an empty image or override the command with a single empty argument | C40.1, C41.1 |
| `bad-nix`, `zero-limit` | Set a Nix source with revision `1` or a file descriptor limit of zero | C16.2, S2.1 |
| `stale-version` | Change the stopped image to `redis` while retaining version `1` | R1.10 |

One additional case, `mint-builtin`, created a second `Default` node policy named `another`.
The model has a [BuiltinStated operation error](../../datamodel/wire/write.dm#L116). R23.3–5
cover updates and deletion. State which creations are restricted and reserve this one to
provisioning.

## Controls

| Case | Observed |
|---|---|
| `toggle-policy` | Disabling the seeded policy with no existing placements committed. |
| `port-repeat` | Two identical forwards in one deployment were rejected as a duplicate key. |
| `empty-label` | An empty space label was rejected. |
| `name-size` | A 65-byte node policy name was rejected. The same bound does not apply to a space label. |
| `name-scope` | A second deployment named `web` in the same space was rejected. A [separate test](../../rust/crates/engine/src/tests.rs#L68) covers different nodes. |
| `primary-drain` | Changing the primary to `MemberDraining` was rejected. |

## Reproduce

Run this from the repository root. It extracts the audited revision and appends the probe only
in a temporary copy. The test reports observations. A green test means the cases ran to
completion. Compare the `AUDIT` lines to the tables above. For regression tests after fixes,
assert each expected refusal and retain positive cases.

```sh
scratch=$(mktemp -d)
git archive bfc37508c747 rust datamodel | tar -x -C "$scratch"
awk '/^```rust$/ { body=1; next } /^```$/ { body=0 } body' \
    docs/future-work/rust-primary-law-probes.md \
    >> "$scratch/rust/crates/engine/src/integration/moves.rs"
(cd "$scratch/rust" && cargo test --locked -p engine --lib law_audit_probes -- --nocapture)
```

The existing suites were run separately in a working-tree copy before adding the probe, using
these commands from the Rust workspace.

```sh
cargo test --locked --offline -p engine -p datamodel -p runtime -p projection -p primary --lib --tests
cargo test --locked --offline -p blocklog -p auth -p protocol --lib --tests
```

<details>
<summary>Probe source for the audited revision</summary>

```rust
#[test]
fn law_audit_probes() -> Result<()> {
    let mut settings = config();
    settings.settings.http_web.enabled.value = BoolSettingValue::Bool(true);
    settings.settings.http_web.listen.value = StringSettingValue::String(":8080".into());
    settings.settings.cluster.listen.value = StringSettingValue::String(":9443".into());
    for case in [
        "host-root",
        "missing-listener",
        "host-ingress",
        "bad-prefix",
        "reserved-80",
        "zero-limit",
        "profile",
        "inverted",
        "mint-builtin",
        "toggle-policy",
        "rename-policy",
        "delete-policy",
        "change-builtin",
        "web-disabled",
        "web-invalid",
        "web-equal",
        "empty-image",
        "empty-arg",
        "bad-nix",
        "port-zero",
        "host-forward",
        "port-cluster",
        "port-repeat",
        "web-bool",
        "web-reverse",
        "relative-path",
        "empty-label",
        "name-size",
        "name-scope",
        "primary-drain",
        "stale-version",
    ] {
        let (_file, mut e) = setup(
            &format!("laws-{case}"),
            vec![settings.clone().into(), domain_policy(1).into()],
        )?;
        let mut d = stopped(0, 1);
        let mut p = allow_nodes();
        let mut c = settings.clone();
        let change = match case {
            "missing-listener" | "host-ingress" | "bad-prefix" | "reserved-80" => {
                let net = &mut d.spec.networking;
                let mut route = crate::tests::https("/");
                match case {
                    "missing-listener" => route.listen.push(IngressListen {
                        node: Some(IngressListenNode::SpecificNode(SpecificNode {
                            node_id: 99,
                        })),
                        addresses: vec![],
                    }),
                    "host-ingress" => net.mode = NetworkingMode::Host,
                    "bad-prefix" => route = crate::tests::https("relative"),
                    _ => {
                        route.config = IngressConfig::TlsPassthroughConfig(TlsPassthroughConfig {
                            host_port: Some(Port(80)),
                            container_port: Port(3000),
                        })
                    }
                }
                net.ingress.push(route);
                Mutation::Create(d.into())
            }
            "profile" => Mutation::Create(
                NodeProfile {
                    id: 0,
                    name: Label("role".into()),
                    ssh: Some(SshServer {
                        mode: SshKeysMode::Exact,
                        password_authentication: false,
                        access: vec![],
                    }),
                    sudo: None,
                }
                .into(),
            ),
            "inverted" => {
                let mut n = policy(1, 2);
                n.id = 0;
                n.source.target = NetworkPolicyPeerTarget::SpacePeer(SpacePeer {
                    space_id: SpaceNumber(1),
                });
                n.ports.push(NetPortMatch {
                    protocol: NetProtocol::Tcp,
                    range: PortRange {
                        start: Port(90),
                        end: Port(80),
                    },
                });
                Mutation::Create(n.into())
            }
            "mint-builtin" => {
                p.id = 0;
                p.name = Name("another".into());
                Mutation::Create(p.into())
            }
            "toggle-policy" => {
                p.disabled = true;
                update(p)
            }
            "rename-policy" => {
                p.name = Name("renamed".into());
                Mutation::Update {
                    entity: p.into(),
                    version: 2,
                }
            }
            "change-builtin" => {
                p.builtin = NodeAccessBuiltin::None;
                Mutation::Update {
                    entity: p.into(),
                    version: 2,
                }
            }
            "delete-policy" => Mutation::Delete {
                entity_type: EntityType::NodeAccessPolicy,
                id: 1,
                version: 2,
            },
            "web-disabled" => {
                c.settings.http_web.enabled.value = BoolSettingValue::Bool(false);
                Mutation::Update {
                    entity: c.into(),
                    version: 2,
                }
            }
            "web-bool" => {
                let value = PlainValue {
                    id: 0,
                    space_id: SpaceNumber(1),
                    fs: PlainValueFs {
                        key: FileName("flag".into()),
                        directory_id: None,
                    },
                    value: "perhaps".into(),
                };
                let id = e.submit(1, ADMIN, op(vec![Mutation::Create(value.into())]))?[0].entity_id;
                c.settings.http_web.enabled.value =
                    BoolSettingValue::PlainValueRef(PlainValueRef {
                        plain_value_id: id,
                        version: PositiveU32(1),
                    });
                Mutation::Update {
                    entity: c.into(),
                    version: 2,
                }
            }
            "web-invalid" => {
                c.settings.http_web.listen.value = StringSettingValue::String("invalid".into());
                Mutation::Update {
                    entity: c.into(),
                    version: 2,
                }
            }
            "web-equal" => {
                c.settings.https_web.enabled.value = BoolSettingValue::Bool(true);
                c.settings.https_web.listen = c.settings.http_web.listen.clone();
                Mutation::Update {
                    entity: c.into(),
                    version: 2,
                }
            }
            "empty-label" => create(""),
            "name-size" => {
                let mut v = allow_nodes();
                v.id = 0;
                v.builtin = NodeAccessBuiltin::None;
                v.name = Name("x".repeat(65));
                Mutation::Create(v.into())
            }
            "web-reverse" => {
                d.spec.networking.port_forwarding.push(PortForward {
                    protocol: PortForwardProtocol::Tcp,
                    host_port: Port(9000),
                    container_port: Port(3000),
                    ip_filter: vec![],
                });
                e.submit(1, ADMIN, op(vec![Mutation::Create(d.clone().into())]))?;
                c.settings.cluster.listen.value = StringSettingValue::String(":9000".into());
                Mutation::Update {
                    entity: c.into(),
                    version: 2,
                }
            }
            "primary-drain" => {
                let mut n = node();
                n.status = NodeLifecycleStatus::MemberDraining;
                Mutation::Update {
                    entity: n.into(),
                    version: 2,
                }
            }
            "name-scope" => {
                e.submit(1, ADMIN, op(vec![Mutation::Create(d.clone().into())]))?;
                Mutation::Create(d.into())
            }
            "stale-version" => {
                d.id =
                    e.submit(1, ADMIN, op(vec![Mutation::Create(d.clone().into())]))?[0].entity_id;
                let DeploymentSpecWorkload::ContainerSpec(ref mut w) = d.spec.workload;
                w.source = ContainerSpecSource::RemoteImage(RemoteImage {
                    image: "redis".into(),
                });
                Mutation::Update {
                    entity: d.into(),
                    version: 2,
                }
            }
            _ => {
                let DeploymentSpecWorkload::ContainerSpec(ref mut w) = d.spec.workload;
                match case {
                    "host-root" => w.runtime.mounts.push(HostMount {
                        host_path: HostPath("/".into()),
                        container_path: ContainerPath("/data".into()),
                        permission: FilePermission::ReadOnly,
                    }),
                    "zero-limit" => w.runtime.file_descriptor_limit = Some(PositiveU32(0)),
                    "empty-image" => {
                        w.source = ContainerSpecSource::RemoteImage(RemoteImage {
                            image: String::new(),
                        })
                    }
                    "empty-arg" => w.runtime.override_command = vec!["".into()],
                    "relative-path" => w.runtime.default_volume.container_path = "relative".into(),
                    "bad-nix" => {
                        w.source = ContainerSpecSource::NixImageBuild(NixImageBuild {
                            repo: "repo".into(),
                            flake: "flake.nix".into(),
                            target: "".into(),
                        })
                    }
                    _ => {
                        let n = &mut d.spec.networking;
                        if case == "host-forward" {
                            n.mode = NetworkingMode::Host
                        }
                        let f = PortForward {
                            protocol: PortForwardProtocol::Tcp,
                            host_port: Port(if case == "port-zero" {
                                0
                            } else if case == "port-cluster" {
                                9443
                            } else {
                                9000
                            }),
                            container_port: Port(3000),
                            ip_filter: vec![],
                        };
                        n.port_forwarding.push(f.clone());
                        if case == "port-repeat" {
                            n.port_forwarding.push(f);
                        }
                    }
                }
                Mutation::Create(d.into())
            }
        };
        let result = e.submit(2, ADMIN, op(vec![change]));
        println!("AUDIT {case} {:?}", result.as_ref().map(|_| "accepted"));
        if result.is_ok() {
            e.commit(&mut Log::default())?;
        }
    }
    Ok(())
}
```

</details>
