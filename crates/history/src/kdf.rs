//! Password-based key derivation for the journal keyring.
//!
//! The journal key is wrapped with a key derived from the user's password.
//! The derivation is PBKDF2-HMAC-SHA256 (RFC 8018) with a per-file random
//! salt and a cost stored in the keyring itself, so the parameters can be
//! raised later without breaking existing journals.
//!
//! Why the primitives live here instead of a crate: `sha2`/`argon2` would add
//! registry dependencies whose locked versions this repository pins in
//! `Cargo.lock`; the journal has to open on an offline machine from the
//! vendored build. The implementation below is a direct transcription of
//! FIPS 180-4 (SHA-256), RFC 2104 (HMAC) and RFC 8018 (PBKDF2), and every
//! layer is checked against the published test vectors in
//! [`tests`] — a wrong constant or rotation fails the build, not a journal.
//!
//! What it is not: this is not constant-time beyond the obvious (all inputs
//! here are a password the user typed and a salt; the tag check that decides
//! whether the password was right happens in AES-GCM, where the crate does
//! that job).

/// SHA-256 round constants, FIPS 180-4 §4.2.2.
const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Initial hash values, FIPS 180-4 §5.3.3.
const H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

const BLOCK: usize = 64;

/// Streaming SHA-256. `Clone` is what makes HMAC cheap: the padded key state
/// is computed once and every message continues from a copy of it.
#[derive(Clone)]
pub struct Sha256 {
    state: [u32; 8],
    buffer: [u8; BLOCK],
    buffered: usize,
    length: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub fn new() -> Self {
        Self {
            state: H0,
            buffer: [0; BLOCK],
            buffered: 0,
            length: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.length = self.length.wrapping_add(data.len() as u64);
        if self.buffered > 0 {
            let take = (BLOCK - self.buffered).min(data.len());
            self.buffer[self.buffered..self.buffered + take].copy_from_slice(&data[..take]);
            self.buffered += take;
            data = &data[take..];
            if self.buffered == BLOCK {
                let block = self.buffer;
                compress(&mut self.state, &block);
                self.buffered = 0;
            }
        }
        while data.len() >= BLOCK {
            let (head, rest) = data.split_at(BLOCK);
            let mut block = [0u8; BLOCK];
            block.copy_from_slice(head);
            compress(&mut self.state, &block);
            data = rest;
        }
        if !data.is_empty() {
            self.buffer[..data.len()].copy_from_slice(data);
            self.buffered = data.len();
        }
    }

    pub fn finish(mut self) -> [u8; 32] {
        let bit_length = self.length.wrapping_mul(8);
        self.buffer[self.buffered] = 0x80;
        self.buffered += 1;
        if self.buffered > BLOCK - 8 {
            self.buffer[self.buffered..].fill(0);
            let block = self.buffer;
            compress(&mut self.state, &block);
            self.buffered = 0;
        }
        self.buffer[self.buffered..BLOCK - 8].fill(0);
        self.buffer[BLOCK - 8..].copy_from_slice(&bit_length.to_be_bytes());
        let block = self.buffer;
        compress(&mut self.state, &block);
        let mut out = [0u8; 32];
        let (words, _) = out.as_chunks_mut::<4>();
        for (chunk, word) in words.iter_mut().zip(self.state.iter()) {
            *chunk = word.to_be_bytes();
        }
        out
    }

    pub fn digest(data: &[u8]) -> [u8; 32] {
        let mut hasher = Self::new();
        hasher.update(data);
        hasher.finish()
    }
}

#[allow(clippy::needless_range_loop)]
fn compress(state: &mut [u32; 8], block: &[u8; BLOCK]) {
    let mut w = [0u32; 64];
    let (words, _) = block.as_chunks::<4>();
    for (word, chunk) in w.iter_mut().take(16).zip(words.iter()) {
        *word = u32::from_be_bytes(*chunk);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let mut a = state[0];
    let mut b = state[1];
    let mut c = state[2];
    let mut d = state[3];
    let mut e = state[4];
    let mut f = state[5];
    let mut g = state[6];
    let mut h = state[7];
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }
    for (slot, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *slot = slot.wrapping_add(value);
    }
}

/// HMAC-SHA256 with the padded key state prepared once (RFC 2104).
pub struct HmacSha256 {
    inner_base: Sha256,
    outer_base: Sha256,
}

impl HmacSha256 {
    pub fn new(key: &[u8]) -> Self {
        let mut padded = [0u8; BLOCK];
        if key.len() > BLOCK {
            padded[..32].copy_from_slice(&Sha256::digest(key));
        } else {
            padded[..key.len()].copy_from_slice(key);
        }
        let mut inner_pad = [0x36u8; BLOCK];
        let mut outer_pad = [0x5cu8; BLOCK];
        for ((inner, outer), byte) in inner_pad
            .iter_mut()
            .zip(outer_pad.iter_mut())
            .zip(padded.iter())
        {
            *inner ^= byte;
            *outer ^= byte;
        }
        let mut inner_base = Sha256::new();
        inner_base.update(&inner_pad);
        let mut outer_base = Sha256::new();
        outer_base.update(&outer_pad);
        Self {
            inner_base,
            outer_base,
        }
    }

    pub fn mac(&self, data: &[u8]) -> [u8; 32] {
        let mut inner = self.inner_base.clone();
        inner.update(data);
        let inner_digest = inner.finish();
        let mut outer = self.outer_base.clone();
        outer.update(&inner_digest);
        outer.finish()
    }
}

/// PBKDF2-HMAC-SHA256. `iterations` of zero are treated as one, which is what
/// RFC 8018 requires.
pub fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32, output: &mut [u8]) {
    let prf = HmacSha256::new(password);
    let iterations = iterations.max(1);
    for (index, chunk) in output.chunks_mut(32).enumerate() {
        let mut seed = Vec::with_capacity(salt.len() + 4);
        seed.extend_from_slice(salt);
        seed.extend_from_slice(&((index as u32) + 1).to_be_bytes());
        let mut previous = prf.mac(&seed);
        let mut accumulated = previous;
        for _ in 1..iterations {
            previous = prf.mac(&previous);
            for (slot, byte) in accumulated.iter_mut().zip(previous.iter()) {
                *slot ^= byte;
            }
        }
        chunk.copy_from_slice(&accumulated[..chunk.len()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn digest_hex(data: &[u8]) -> String {
        hex(&Sha256::digest(data))
    }

    // FIPS 180-4 / NIST example messages.
    #[test]
    fn sha256_matches_the_published_vectors() {
        assert_eq!(
            digest_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            digest_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            digest_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // One million 'a', split across updates: exercises buffering, the
        // length counter and the two-block padding path.
        let mut hasher = Sha256::new();
        let chunk = vec![b'a'; 1000];
        for _ in 0..1000 {
            hasher.update(&chunk);
        }
        assert_eq!(
            hex(&hasher.finish()),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn sha256_handles_block_boundaries() {
        // 55, 56, 64 and 65 bytes are where the padding changes shape.
        for length in [55usize, 56, 63, 64, 65, 119, 120, 128] {
            let data = vec![b'x'; length];
            let one_shot = Sha256::digest(&data);
            let mut split = Sha256::new();
            split.update(&data[..length / 3]);
            split.update(&data[length / 3..]);
            assert_eq!(one_shot, split.finish(), "length {length}");
        }
    }

    // RFC 4231 test cases 1, 2 and 6.
    #[test]
    fn hmac_matches_rfc_4231() {
        let case1 = HmacSha256::new(&[0x0b; 20]).mac(b"Hi There");
        assert_eq!(
            hex(&case1),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        let case2 = HmacSha256::new(b"Jefe").mac(b"what do ya want for nothing?");
        assert_eq!(
            hex(&case2),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        // A key longer than the block size is hashed first.
        let long_key = vec![0xaa; 131];
        let case6 = HmacSha256::new(&long_key)
            .mac(b"Test Using Larger Than Block-Size Key - Hash Key First");
        assert_eq!(
            hex(&case6),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    // Well-known PBKDF2-HMAC-SHA256 vectors (the SHA-256 counterparts of the
    // RFC 6070 set, used by RFC 7914 and the Argon2 reference).
    #[test]
    fn pbkdf2_matches_the_published_vectors() {
        let mut out = [0u8; 32];
        pbkdf2_hmac_sha256(b"password", b"salt", 1, &mut out);
        assert_eq!(
            hex(&out),
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        );
        pbkdf2_hmac_sha256(b"password", b"salt", 2, &mut out);
        assert_eq!(
            hex(&out),
            "ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43"
        );
        pbkdf2_hmac_sha256(b"password", b"salt", 4096, &mut out);
        assert_eq!(
            hex(&out),
            "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a"
        );
    }

    #[test]
    fn pbkdf2_spans_more_than_one_block() {
        // dkLen = 40 crosses the 32-byte HMAC output: the second block is
        // computed with the counter and must match the published value.
        let mut out = [0u8; 40];
        pbkdf2_hmac_sha256(
            b"passwordPASSWORDpassword",
            b"saltSALTsaltSALTsaltSALTsaltSALTsalt",
            4096,
            &mut out,
        );
        assert_eq!(
            hex(&out),
            "348c89dbcbd32b2f32d814b8116e84cf2b17347ebc1800181c4e2a1fb8dd53e1c635518c7dac47e9"
        );
    }

    #[test]
    fn a_zero_iteration_count_is_treated_as_one() {
        let mut one = [0u8; 32];
        let mut zero = [0u8; 32];
        pbkdf2_hmac_sha256(b"password", b"salt", 1, &mut one);
        pbkdf2_hmac_sha256(b"password", b"salt", 0, &mut zero);
        assert_eq!(one, zero);
    }
}
