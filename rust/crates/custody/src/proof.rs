//! Two-of-two additive coordinates. For TDH2a both coordinates are secret.
//! With one base only the first coordinate is used. All scalar encodings on
//! the wire are canonical. See the suite description in the crate README.
use super::*;
use curve25519_dalek::constants::RISTRETTO_BASEPOINT_POINT as G;
use curve25519_dalek::traits::Identity;

pub(super) type Vector = [Scalar; 2];
pub(super) type Bases = [Point; 2];

pub(super) fn scalar(bytes: Hash) -> Option<Scalar> {
    Scalar::from_canonical_bytes(bytes).into()
}

fn second_base() -> Point {
    static H: std::sync::OnceLock<Point> = std::sync::OnceLock::new();
    *H.get_or_init(|| {
        Point::from_uniform_bytes(
            &Sha512::digest(b"OpenDeploy/TDH2a/ristretto255/second-generator/v1").into(),
        )
    })
}

fn bases(suite: CustodySuite) -> Bases {
    [
        G,
        if suite == Tdh2a {
            second_base()
        } else {
            Point::identity()
        },
    ]
}

pub(super) fn sample(suite: CustodySuite) -> Option<Zeroizing<Vector>> {
    Some(Zeroizing::new([
        *fresh()?,
        if suite == Tdh2a {
            *fresh()?
        } else {
            Scalar::ZERO
        },
    ]))
}

pub(super) fn offset(seed: &Hash, domain: &Hash) -> Zeroizing<Vector> {
    let bytes = derive::<128>(seed, domain);
    Zeroizing::new([
        Scalar::from_bytes_mod_order_wide(bytes[..64].try_into().unwrap()),
        Scalar::from_bytes_mod_order_wide(bytes[64..].try_into().unwrap()),
    ])
}

pub(super) fn verification(key: &Vector, suite: CustodySuite) -> Point {
    let p = Point::mul_base(&key[0]);
    if suite == Tdh2a {
        p + key[1] * second_base()
    } else {
        p
    }
}

pub(super) fn dot(x: &Vector, b: &Bases) -> Point {
    let p = x[0] * b[0];
    if b[1].is_identity() {
        p
    } else {
        p + x[1] * b[1]
    }
}

fn challenge(domain: &[u8], context: &Hash, points: &[Point]) -> Scalar {
    let mut h = Sha512::new();
    h.update(hash(domain, &[context]));
    for p in points {
        h.update(p.compress().as_bytes());
    }
    Scalar::from_bytes_mod_order_wide(&h.finalize().into())
}

pub(super) fn ephemeral(suite: CustodySuite, r: &Scalar) -> Bases {
    let [g, h] = bases(suite);
    [r * g, if suite == Tdh2a { r * h } else { h }]
}

fn writer_challenge(w: &DataKeyWrap, context: &Hash, v: Bases, t: Bases) -> Scalar {
    let transcript = hash(b"writer ciphertext", &[context, &w.ciphertext]);
    challenge(b"writer proof", &transcript, &[v[0], v[1], t[0], t[1]])
}

pub(super) fn wrap(
    key: &CustodyKeyContext,
    value: &[u8],
    origin: Hash,
    dek: &Hash,
) -> Option<DataKeyWrap> {
    let r = fresh()?;
    let v = ephemeral(key.suite, &r);
    let mut w = DataKeyWrap {
        point: encode(v[0]),
        second: (key.suite == Tdh2a).then(|| encode(v[1])),
        origin,
        ciphertext: Vec::new(),
        challenge: [0; 32],
        response: [0; 32],
    };
    let context = wrap_context(key, value, &w);
    let encryption = shared(*r * point(key.key.public_key()?)?, &context)?;
    w.ciphertext = seal(&encryption, &context, dek)?;
    let nonce = fresh()?;
    let c = writer_challenge(&w, &context, v, ephemeral(key.suite, &nonce));
    w.challenge = c.to_bytes();
    w.response = (*nonce + c * *r).to_bytes();
    Some(w)
}

/// Check the full equality proof before multiplying either point by a share.
pub(super) fn checked(parts: &CustodialWriteParts) -> Option<Bases> {
    let w = &parts.wrap;
    let suite = parts.custody.suite;
    if parts.encrypted_value.0.len() <= 40
        || w.ciphertext.len() != 72
        || (suite == Tdh2a) != w.second.is_some()
    {
        return None;
    }
    point(parts.custody.key.public_key()?)?;
    let v = [
        point(w.point)?,
        match w.second {
            Some(p) => point(p)?,
            None => Point::identity(),
        },
    ];
    let c = scalar(w.challenge)?;
    let z = scalar(w.response)?;
    let [a, b] = ephemeral(suite, &z);
    let t = [a - c * v[0], if suite == Tdh2a { b - c * v[1] } else { b }];
    let context = wrap_context(&parts.custody, &parts.encrypted_value.0, w);
    (writer_challenge(w, &context, v, t) == c).then_some(v)
}

fn response(k: &Vector, c: Scalar, x: &Vector) -> Zeroizing<Vector> {
    Zeroizing::new([k[0] + c * x[0], k[1] + c * x[1]])
}

pub(super) fn possession(share: &Share, context: Hash) -> Option<ShareProof> {
    let k = sample(share.suite)?;
    let u = verification(&share.secret, share.suite);
    let c = challenge(b"possession", &context, &[u, verification(&k, share.suite)]);
    let z = response(&k, c, &share.secret);
    Some(ShareProof {
        point: encode(u),
        proof: datamodel::entities::core::ShareProof {
            challenge: c.to_bytes(),
            response: z[0].to_bytes(),
            second_response: (share.suite == Tdh2a).then(|| z[1].to_bytes()),
        },
    })
}

pub(super) fn check_possession(
    suite: CustodySuite,
    p: &ShareProof,
    context: Hash,
) -> Option<Point> {
    if (suite == Tdh2a) != p.proof.second_response.is_some() {
        return None;
    }
    let u = point(p.point)?;
    let c = scalar(p.proof.challenge)?;
    let z = [
        scalar(p.proof.response)?,
        match p.proof.second_response {
            Some(y) => scalar(y)?,
            None => Scalar::ZERO,
        },
    ];
    let t = verification(&z, suite) - c * u;
    (challenge(b"possession", &context, &[u, t]) == c).then_some(u)
}

// A partial proves knowledge of the same representation of U on the
// generators and W on the ephemeral points. Both W and its proof travel
// INSIDE the recipient ciphertext. Wire order is W, challenge, zx, zy.
pub(super) fn partial(share: &Share, v: &Bases, context: &Hash) -> Option<Zeroizing<Vec<u8>>> {
    let k = sample(share.suite)?;
    let u = verification(&share.secret, share.suite);
    let w = dot(&share.secret, v);
    let c = challenge(
        b"partial",
        context,
        &[v[0], v[1], u, w, verification(&k, share.suite), dot(&k, v)],
    );
    let z = response(&k, c, &share.secret);
    let mut out = Zeroizing::new(Vec::with_capacity(128));
    out.extend_from_slice(&encode(w));
    out.extend_from_slice(c.as_bytes());
    out.extend_from_slice(z[0].as_bytes());
    out.extend_from_slice(z[1].as_bytes());
    Some(out)
}

pub(super) fn check_partial(v: &Bases, u: Point, context: &Hash, bytes: &[u8]) -> Option<Point> {
    if bytes.len() != 128 {
        return None;
    }
    let w = point(bytes[..32].try_into().ok()?)?;
    let c = scalar(bytes[32..64].try_into().ok()?)?;
    let z = [
        scalar(bytes[64..96].try_into().ok()?)?,
        scalar(bytes[96..].try_into().ok()?)?,
    ];
    let t = verification(&z, Tdh2a) - c * u;
    let t2 = dot(&z, v) - c * w;
    (challenge(b"partial", context, &[v[0], v[1], u, w, t, t2]) == c).then_some(w)
}
