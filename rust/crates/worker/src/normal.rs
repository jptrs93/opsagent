//! The form a node gives a value before it states it, so the primary
//! refuses nothing an honest node sends. A descriptive text is cut to its
//! form, a list to its first entries, and a value that must be exact is
//! only checked.
use serde_json::Value;

pub(crate) const MAX_MISSING_ACCOUNTS: usize = 256;
pub(crate) const MAX_HOST_ADDRESSES: usize = 256;
pub(crate) const MAX_DEVICES: usize = 64;

const MAX_SOFTWARE_VERSION: usize = 64;
const SOFTWARE_VERSION_MARKS: &str = "+._:~-";
const MAX_DEVICE_MODEL: usize = 64;
const MAX_DEVICE_ID: usize = 64;
const MAX_IMAGE_REFERENCE: usize = 512;
const MAX_ACME_TOKEN: usize = 256;
const ACME_THUMBPRINT: usize = 43;

fn formed(s: &str, max: usize, rest: &[u8]) -> bool {
    let bytes = s.as_bytes();
    bytes.len() <= max
        && bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        && bytes
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || rest.contains(c))
}

pub(crate) fn software_version(raw: &str) -> Option<String> {
    let mut version = String::new();
    for c in raw.chars() {
        if version.len() == MAX_SOFTWARE_VERSION {
            break;
        }
        if c.is_ascii_alphanumeric() || !version.is_empty() && SOFTWARE_VERSION_MARKS.contains(c) {
            version.push(c);
        }
    }
    (!version.is_empty()).then_some(version)
}

pub(crate) fn device_model(raw: &str) -> Option<String> {
    let printable: String = raw.chars().filter(|c| (' '..='~').contains(c)).collect();
    let mut model = printable.trim_matches(' ');
    if model.len() > MAX_DEVICE_MODEL {
        model = model[..MAX_DEVICE_MODEL].trim_end_matches(' ');
    }
    (!model.is_empty()).then(|| model.to_owned())
}

pub(crate) fn first<T, K: Ord>(mut list: Vec<T>, max: usize, key: impl Fn(&T) -> K) -> Vec<T> {
    list.sort_by_key(&key);
    list.dedup_by_key(|entry| key(&*entry));
    list.truncate(max);
    list
}

pub(crate) fn account_name(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() <= 32
        && bytes
            .first()
            .is_some_and(|c| c.is_ascii_lowercase() || *c == b'_')
        && bytes
            .iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_-".contains(c))
}

pub(crate) fn device_id(s: &str) -> bool {
    formed(s, MAX_DEVICE_ID, b"_.:-")
}

pub(crate) fn image_reference(s: &str) -> bool {
    formed(s, MAX_IMAGE_REFERENCE, b"_./:@+-")
}

fn base64_url(s: &str) -> bool {
    s.bytes()
        .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
}

pub(crate) fn acme_token(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_ACME_TOKEN && base64_url(s)
}

pub(crate) fn acme_key_authorization(s: &str) -> bool {
    s.split_once('.').is_some_and(|(token, thumbprint)| {
        acme_token(token) && thumbprint.len() == ACME_THUMBPRINT && base64_url(thumbprint)
    })
}

fn keep(list: &mut Value, formed: fn(&str) -> bool, of: impl Fn(&Value) -> &Value, what: &str) {
    let Some(list) = list.as_array_mut() else {
        return;
    };
    list.retain(|entry| {
        let held = of(entry).as_str().is_some_and(formed);
        if !held {
            left_out(what, of(entry));
        }
        held
    });
}

fn left_out(what: &str, value: &Value) {
    let text: String = value.to_string().chars().take(80).collect();
    log::warn!(
        target: "opendeploy",
        "The reconciler stated the {what} {text} outside its form. The node does not report it."
    );
}

fn run(status: &mut Value) {
    for (part, field) in [("preparer", "artifact"), ("runner", "running_artifact")] {
        let Some(part) = status.get_mut(part).and_then(Value::as_object_mut) else {
            continue;
        };
        let Some(reference) = part.get(field).and_then(Value::as_str) else {
            continue;
        };
        if !reference.is_empty() && !image_reference(reference) {
            left_out("image reference", &part[field]);
            part.remove(field);
        }
    }
    if let Some(devices) = status.get_mut("runner").and_then(|r| r.get_mut("devices")) {
        keep(devices, device_id, |id| id, "device id");
    }
}

/// Leave out of a frame of the reconciler each value that must be exact
/// and is outside its form, and log it. A status is stored after this, so
/// a value is logged when it is stated and not each time it is sent.
pub(crate) fn exact(kind: &str, frame: &mut Value) {
    match kind {
        "instance" => run(frame),
        "node_status" => {
            if let Some(proxy) = frame.get_mut("proxy") {
                run(proxy)
            }
        }
        "host_status" => {
            if let Some(accounts) = frame.get_mut("missing_accounts") {
                keep(accounts, account_name, |name| name, "account name")
            }
        }
        "facts" => {
            if let Some(devices) = frame.get_mut("capacity").and_then(|c| c.get_mut("devices")) {
                keep(devices, device_id, |d| &d["id"], "device id")
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_software_version(s: &str) -> bool {
        formed(s, MAX_SOFTWARE_VERSION, SOFTWARE_VERSION_MARKS.as_bytes())
    }

    fn is_device_model(s: &str) -> bool {
        !s.is_empty()
            && s.len() <= MAX_DEVICE_MODEL
            && !s.starts_with(' ')
            && !s.ends_with(' ')
            && s.bytes().all(|c| (b' '..=b'~').contains(&c))
    }

    #[test]
    fn a_version_is_cut_to_its_form() {
        let long = "1.".repeat(40);
        for (raw, want) in [
            ("570.86.16", Some("570.86.16")),
            ("535.183.01", Some("535.183.01")),
            ("1.17.4", Some("1.17.4")),
            ("1.17.4-1", Some("1.17.4-1")),
            ("1.17.0-rc.1", Some("1.17.0-rc.1")),
            ("1.17.4~rc.1-1", Some("1.17.4~rc.1-1")),
            ("1:1.17.4-1", Some("1:1.17.4-1")),
            ("1:570.86.15-0ubuntu1", Some("1:570.86.15-0ubuntu1")),
            (":1.2", Some("1.2")),
            ("~1.2", Some("1.2")),
            ("1.2/3", Some("1.23")),
            ("2.3.7", Some("2.3.7")),
            ("1.5.3+dev", Some("1.5.3+dev")),
            ("v0.0.666", Some("v0.0.666")),
            ("0.1.0", Some("0.1.0")),
            ("0.0.666-3-g01135b7b", Some("0.0.666-3-g01135b7b")),
            (" 570.86.16\n", Some("570.86.16")),
            ("-rc1", Some("rc1")),
            ("1.2 (build 7)", Some("1.2build7")),
            ("版本 1.2", Some("1.2")),
            (long.as_str(), Some(&long[..64])),
            ("", None),
            ("~~ \n", None),
            (":~", None),
            ("...", None),
        ] {
            let got = software_version(raw);
            assert_eq!(got.as_deref(), want, "{raw:?}");
            assert!(got.as_deref().is_none_or(is_software_version), "{raw:?}");
            if is_software_version(raw) {
                assert_eq!(got.as_deref(), Some(raw));
            }
        }
    }

    #[test]
    fn a_device_model_is_cut_to_its_form() {
        let long = "NVIDIA RTX 6000 Ada Generation with a name that a driver made far too long";
        let spaced = format!("{} y", "x".repeat(63));
        for (raw, want) in [
            ("NVIDIA GeForce RTX 4090", Some("NVIDIA GeForce RTX 4090")),
            ("Tesla T4", Some("Tesla T4")),
            ("NVIDIA A100-SXM4-80GB", Some("NVIDIA A100-SXM4-80GB")),
            ("NVIDIA H100 80GB HBM3", Some("NVIDIA H100 80GB HBM3")),
            ("  Quadro P2000 \t", Some("Quadro P2000")),
            ("GeForce\u{ae} RTX\u{2122} 3080", Some("GeForce RTX 3080")),
            ("Tesla\0T4\u{1b}[0m", Some("TeslaT4[0m")),
            (long, Some(&long[..64])),
            (spaced.as_str(), Some(&spaced[..63])),
            ("", None),
            (" \t\n", None),
            ("\u{663e}\u{5361}", None),
        ] {
            let got = device_model(raw);
            assert_eq!(got.as_deref(), want, "{raw:?}");
            assert!(got.as_deref().is_none_or(is_device_model), "{raw:?}");
            if is_device_model(raw) {
                assert_eq!(got.as_deref(), Some(raw));
            }
        }
    }

    #[test]
    fn a_list_is_its_first_entries_in_order_each_once() {
        let mut accounts: Vec<String> = (0..300).rev().map(|i| format!("user{i:03}")).collect();
        accounts.extend(["zed".into(), "ops".into(), "zed".into()]);
        let stated = first(accounts, MAX_MISSING_ACCOUNTS, String::clone);
        assert_eq!(stated.len(), 256);
        assert_eq!(stated[0], "ops");
        assert_eq!(stated[1], "user000");
        assert_eq!(stated[255], "user254");
        assert!(stated.windows(2).all(|p| p[0] < p[1]));

        let few = vec!["zed".to_owned(), "amy".into(), "zed".into()];
        assert_eq!(
            first(few, MAX_MISSING_ACCOUNTS, String::clone),
            ["amy", "zed"]
        );
        assert!(first(Vec::<String>::new(), MAX_DEVICES, String::clone).is_empty());

        let addresses: Vec<std::net::IpAddr> = (0..=255u8)
            .rev()
            .flat_map(|i| [[10, 0, 0, i].into(), [10, 0, 1, i].into()])
            .chain([[10, 0, 0, 7].into()])
            .collect();
        let stated = first(addresses, MAX_HOST_ADDRESSES, ToString::to_string);
        assert_eq!(stated.len(), 256);
        assert!(
            stated
                .windows(2)
                .all(|p| p[0].to_string() < p[1].to_string())
        );

        let devices: Vec<(u32, String)> = (0..70)
            .rev()
            .map(|i| (1, format!("GPU-{i:04}")))
            .chain([(1, "GPU-0003".to_owned())])
            .collect();
        let stated = first(devices, MAX_DEVICES, Clone::clone);
        assert_eq!(stated.len(), 64);
        assert_eq!(stated[3], (1, "GPU-0003".to_owned()));
        assert_eq!(stated[63], (1, "GPU-0063".to_owned()));
    }

    #[test]
    fn a_value_that_is_never_altered_is_in_its_form_or_not() {
        let cases: [(&str, fn(&str) -> bool, &[&str], &[&str]); 5] = [
            (
                "account name",
                account_name,
                &[
                    "root",
                    "ops",
                    "_apt",
                    "deploy-1",
                    "systemd-network",
                    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                ],
                &[
                    "",
                    "Ops",
                    "1ops",
                    "-ops",
                    "ops root",
                    "ops\nroot",
                    "../x",
                    "ALL",
                    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                ],
            ),
            (
                "device id",
                device_id,
                &[
                    "GPU-8f6d3a52-9c1e-4b7a-a2d0-5e3c1b9f7a64",
                    "MIG-GPU-8f6d3a52-9c1e-4b7a-a2d0-5e3c1b9f7a64",
                    "0000:65:00.0",
                    "0",
                ],
                &[
                    "",
                    "-GPU",
                    "GPU 1",
                    "GPU/1",
                    "nvidia.com/gpu=0",
                    "GPU-1\n",
                    "GPU-8f6d3a52-9c1e-4b7a-a2d0-5e3c1b9f7a64-8f6d3a52-9c1e-4b7a-a2d0-5e3c1b9f7a64",
                ],
            ),
            (
                "image reference",
                image_reference,
                &[
                    "docker.io/library/postgres:17.2",
                    "ghcr.io/example/app@sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
                    "registry.example.com:5000/team/app:v1.2.3",
                    "opendeploy.local/nix-docker-build/12/9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08:latest",
                    "opendeploy-net:v0.0.666",
                ],
                &[
                    "",
                    ":latest",
                    "/app",
                    "app latest",
                    "app:latest\n",
                    "app?tag",
                ],
            ),
            (
                "ACME token",
                acme_token,
                &["evaGxfADs6pSRb2LAv9IZf17Dt3juxGJ-PCt92wr-oA", "a"],
                &["", "a.b", "a b", "a/b", "a=", "a\n"],
            ),
            (
                "ACME key authorization",
                acme_key_authorization,
                &[
                    "evaGxfADs6pSRb2LAv9IZf17Dt3juxGJ-PCt92wr-oA.9jg46WB3rR_AHD-EBXdN7cBkH1WOu0tA3M9fm21mqTI",
                ],
                &[
                    "",
                    "evaGxfADs6pSRb2LAv9IZf17Dt3juxGJ-PCt92wr-oA",
                    "evaGxfADs6pSRb2LAv9IZf17Dt3juxGJ-PCt92wr-oA.short",
                    ".9jg46WB3rR_AHD-EBXdN7cBkH1WOu0tA3M9fm21mqTI",
                    "token.9jg46WB3rR_AHD-EBXdN7cBkH1WOu0tA3M9fm21mqTI.",
                    "to ken.9jg46WB3rR_AHD-EBXdN7cBkH1WOu0tA3M9fm21mqTI",
                    "token.9jg46WB3rR_AHD-EBXdN7cBkH1WOu0tA3M9fm21mqT=",
                ],
            ),
        ];
        for (name, is, valid, not) in cases {
            for v in valid {
                assert!(is(v), "{v:?} is refused as a {name}");
            }
            for v in not {
                assert!(!is(v), "{v:?} is taken as a {name}");
            }
        }
        assert!(image_reference(&format!("a{}", "b".repeat(511))));
        assert!(!image_reference(&format!("a{}", "b".repeat(512))));
        assert!(acme_token(&"a".repeat(256)));
        assert!(!acme_token(&"a".repeat(257)));
    }
}
