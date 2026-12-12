use crate::rng::Rng;

const WORDS: &[&str] = &[
    "ledger",
    "billing",
    "auth",
    "search",
    "ingest",
    "export",
    "notify",
    "report",
    "sync",
    "gateway",
    "scheduler",
    "cache",
    "metrics",
    "orders",
    "catalog",
    "pricing",
    "inventory",
    "payments",
    "accounts",
    "profile",
    "media",
    "thumbnails",
    "mailer",
    "webhooks",
    "audit",
    "analytics",
    "forecast",
    "matching",
    "routing",
    "geo",
    "chat",
    "feed",
    "ranking",
    "fraud",
    "risk",
    "quotes",
    "trades",
    "alerts",
    "backup",
    "importer",
    "booking",
    "radiology",
    "imaging",
    "flipping",
    "market",
    "prices",
    "telemetry",
    "ledgerdb",
    "queue",
    "registry",
];

const KINDS: &[&str] = &[
    "api", "worker", "web", "cron", "consumer", "service", "proxy", "ui", "job", "bot", "db",
    "admin", "sync",
];

const ENV_KEYS: &[&str] = &[
    "DATABASE_URL",
    "REDIS_URL",
    "LOG_LEVEL",
    "PORT",
    "RUST_LOG",
    "NODE_ENV",
    "API_KEY",
    "SENTRY_DSN",
    "S3_BUCKET",
    "S3_ENDPOINT",
    "QUEUE_URL",
    "WORKERS",
    "TIMEOUT_SECONDS",
    "FEATURE_FLAGS",
    "OTEL_EXPORTER_OTLP_ENDPOINT",
    "SMTP_HOST",
    "JWT_SECRET",
    "STRIPE_KEY",
    "CACHE_TTL",
    "MAX_CONNECTIONS",
    "REGION",
    "PUBLIC_URL",
    "ALLOWED_ORIGINS",
    "BATCH_SIZE",
    "GOMAXPROCS",
    "JAVA_OPTS",
    "UPSTREAM_URL",
    "WEBHOOK_SECRET",
    "POLL_INTERVAL",
    "TZ",
];

const FIRST_NAMES: &[&str] = &[
    "alex", "sam", "jo", "kim", "lee", "max", "ana", "eli", "noa", "ira", "ola", "kai", "ren",
    "zoe", "tom", "mia", "ben", "lia", "dan", "eva",
];

const LAST_NAMES: &[&str] = &[
    "smith", "ng", "patel", "garcia", "kowalski", "tanaka", "obi", "silva", "moreau", "berg",
    "rossi", "khan", "novak", "jensen", "walsh", "costa", "hughes", "park",
];

const USER_AGENTS: &[&str] = &[
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.2 Safari/605.1.15",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
];

const PACKAGES: &[&str] = &[
    "htop",
    "git",
    "curl",
    "jq",
    "tmux",
    "vim",
    "ripgrep",
    "fd",
    "bat",
    "iotop",
    "ncdu",
    "tcpdump",
    "strace",
    "lsof",
    "rsync",
    "zstd",
    "sqlite",
    "postgresql_16",
    "dig",
    "mtr",
    "nvme-cli",
    "smartmontools",
    "wireguard-tools",
    "nftables",
    "btop",
    "duf",
];

const NIX_BASE32: &[u8] = b"0123456789abcdfghijklmnpqrsvwxyz";
const BASE64URL: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const BASE64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const HEX: &[u8] = b"0123456789abcdef";

pub(crate) fn word(rng: &mut Rng) -> &'static str {
    WORDS[rng.index(WORDS.len())]
}

pub(crate) fn deployment_name(rng: &mut Rng, id: u64) -> String {
    format!("{}-{}-{id}", rng.pick(WORDS), rng.pick(KINDS))
}

pub(crate) fn space_name(rng: &mut Rng) -> String {
    rng.pick(WORDS).to_string()
}

pub(crate) fn person(rng: &mut Rng) -> (String, String) {
    let first = rng.pick(FIRST_NAMES);
    let last = rng.pick(LAST_NAMES);
    let mut display = String::new();
    for (at, part) in [first, last].iter().enumerate() {
        if at > 0 {
            display.push(' ');
        }
        let mut chars = part.chars();
        display.extend(chars.next().map(|c| c.to_ascii_uppercase()));
        display.extend(chars);
    }
    (format!("{first}.{last}"), display)
}

pub(crate) fn of_alphabet(rng: &mut Rng, alphabet: &[u8], length: usize) -> String {
    (0..length)
        .map(|_| char::from(*rng.pick(alphabet)))
        .collect()
}

pub(crate) fn base64url(rng: &mut Rng, length: usize) -> String {
    of_alphabet(rng, BASE64URL, length)
}

pub(crate) fn hex(rng: &mut Rng, length: usize) -> String {
    of_alphabet(rng, HEX, length)
}

pub(crate) fn store_path(rng: &mut Rng, name: &str) -> String {
    let hash = of_alphabet(rng, NIX_BASE32, 32);
    let version = format!("{}.{}.{}", rng.below(4), rng.below(30), rng.below(200));
    format!("/nix/store/{hash}-{name}-{version}")
}

pub(crate) fn image(rng: &mut Rng) -> String {
    format!(
        "ghcr.io/{}/{}:{}.{}.{}",
        rng.pick(WORDS),
        rng.pick(WORDS),
        rng.below(5),
        rng.below(40),
        rng.below(100)
    )
}

pub(crate) fn private_address(rng: &mut Rng) -> String {
    format!(
        "10.{}.{}.{}",
        rng.below(256),
        rng.below(256),
        rng.between(1, 254)
    )
}

pub(crate) fn public_address(rng: &mut Rng) -> String {
    format!(
        "{}.{}.{}.{}",
        rng.between(11, 223),
        rng.below(256),
        rng.below(256),
        rng.between(1, 254)
    )
}

pub(crate) fn user_agent(rng: &mut Rng) -> String {
    rng.pick(USER_AGENTS).to_string()
}

pub(crate) fn package(rng: &mut Rng) -> String {
    rng.pick(PACKAGES).to_string()
}

pub(crate) fn ssh_key(rng: &mut Rng, owner: &str) -> String {
    format!(
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI{} {owner}@{}",
        of_alphabet(rng, BASE64, 43),
        rng.pick(WORDS)
    )
}

pub(crate) fn env_key(rng: &mut Rng) -> String {
    rng.pick(ENV_KEYS).to_string()
}

pub(crate) fn env_literal(rng: &mut Rng) -> String {
    match rng.below(7) {
        0 => format!(
            "postgres://{}@db.{}.internal:5432/{}",
            rng.pick(WORDS),
            rng.pick(WORDS),
            rng.pick(WORDS)
        ),
        1 => rng.between(1, 65_535).to_string(),
        2 => rng
            .pick(&["info", "debug", "warn", "error", "trace"])
            .to_string(),
        3 => format!(
            "https://{}.example.com/{}",
            rng.pick(WORDS),
            rng.pick(WORDS)
        ),
        4 => (0..rng.between(2, 5))
            .map(|_| rng.pick(WORDS).to_string())
            .collect::<Vec<String>>()
            .join(","),
        5 => rng
            .pick(&["true", "false", "production", "staging"])
            .to_string(),
        _ => format!("{}={}", rng.pick(WORDS), rng.between(1, 1000)),
    }
}

pub(crate) fn preferences(rng: &mut Rng, size: usize) -> String {
    let mut text = String::from("{");
    while text.len() < size {
        if text.len() > 1 {
            text.push(',');
        }
        let width = rng.between(60, 320);
        text.push_str(&format!(
            "\"{}.{}\":{{\"columns\":[\"{}\",\"{}\",\"{}\"],\"width\":{width},\"sort\":\"{}\"}}",
            rng.pick(WORDS),
            rng.pick(KINDS),
            rng.pick(WORDS),
            rng.pick(WORDS),
            rng.pick(KINDS),
            rng.pick(&["asc", "desc"])
        ));
    }
    text.push('}');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_have_their_forms() {
        let mut rng = Rng::new(3, "names");
        assert!(deployment_name(&mut rng, 7).ends_with("-7"));
        let path = store_path(&mut rng, "server");
        assert!(path.starts_with("/nix/store/") && path.len() > 50, "{path}");
        assert_eq!(hex(&mut rng, 10).len(), 10);
        let (username, display) = person(&mut rng);
        assert!(username.contains('.') && display.contains(' '));
        let preferences = preferences(&mut rng, 500);
        assert!(preferences.len() >= 500 && preferences.ends_with('}'));
        assert!(ssh_key(&mut rng, "ops").starts_with("ssh-ed25519 "));
    }
}
