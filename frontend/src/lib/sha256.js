// An incremental SHA-256. A file is hashed as it is read, a part at a time,
// so its bytes are never held in memory whole. crypto.subtle hashes a
// buffer it is given whole, and only on a page served over TLS.

const K = new Uint32Array([
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
]);

// newSha256 is a hash in progress: update takes the next bytes as a
// Uint8Array, and digest returns the 32 bytes of the hash of all of them.
export function newSha256() {
    const h = new Uint32Array([0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19]);
    const block = new Uint8Array(64), w = new Uint32Array(64);
    let filled = 0, length = 0;

    const compress = (bytes, at) => {
        for (let i = 0; i < 16; i++) {
            const p = at + 4 * i;
            w[i] = bytes[p] << 24 | bytes[p + 1] << 16 | bytes[p + 2] << 8 | bytes[p + 3];
        }
        for (let i = 16; i < 64; i++) {
            const x = w[i - 15], y = w[i - 2];
            const s0 = (x >>> 7 | x << 25) ^ (x >>> 18 | x << 14) ^ (x >>> 3);
            const s1 = (y >>> 17 | y << 15) ^ (y >>> 19 | y << 13) ^ (y >>> 10);
            w[i] = w[i - 16] + s0 + w[i - 7] + s1;
        }
        let a = h[0], b = h[1], c = h[2], d = h[3], e = h[4], f = h[5], g = h[6], hh = h[7];
        for (let i = 0; i < 64; i++) {
            const s1 = (e >>> 6 | e << 26) ^ (e >>> 11 | e << 21) ^ (e >>> 25 | e << 7);
            const t1 = (hh + s1 + ((e & f) ^ (~e & g)) + K[i] + w[i]) | 0;
            const s0 = (a >>> 2 | a << 30) ^ (a >>> 13 | a << 19) ^ (a >>> 22 | a << 10);
            const t2 = (s0 + ((a & b) ^ (a & c) ^ (b & c))) | 0;
            hh = g; g = f; f = e; e = (d + t1) | 0;
            d = c; c = b; b = a; a = (t1 + t2) | 0;
        }
        h[0] += a; h[1] += b; h[2] += c; h[3] += d; h[4] += e; h[5] += f; h[6] += g; h[7] += hh;
    };

    const update = (bytes) => {
        length += bytes.length;
        let at = 0;
        if (filled) {
            at = Math.min(64 - filled, bytes.length);
            block.set(bytes.subarray(0, at), filled);
            filled += at;
            if (filled < 64) return;
            compress(block, 0);
            filled = 0;
        }
        for (; at + 64 <= bytes.length; at += 64) compress(bytes, at);
        if (at < bytes.length) {
            block.set(bytes.subarray(at), 0);
            filled = bytes.length - at;
        }
    };

    const digest = () => {
        const bits = length * 8;
        const pad = new Uint8Array((filled < 56 ? 56 : 120) - filled + 8);
        pad[0] = 0x80;
        const end = new DataView(pad.buffer);
        end.setUint32(pad.length - 8, Math.floor(bits / 2 ** 32));
        end.setUint32(pad.length - 4, bits >>> 0);
        update(pad);
        const out = new Uint8Array(32), view = new DataView(out.buffer);
        for (let i = 0; i < 8; i++) view.setUint32(4 * i, h[i]);
        return out;
    };

    return {update, digest};
}

// sha256Of is the hash of a Uint8Array or of a Blob, which is read as a
// stream.
export async function sha256Of(body) {
    const hash = newSha256();
    if (body instanceof Uint8Array) {
        hash.update(body);
        return hash.digest();
    }
    const reader = body.stream().getReader();
    for (;;) {
        const {done, value} = await reader.read();
        if (done) return hash.digest();
        hash.update(value);
    }
}
