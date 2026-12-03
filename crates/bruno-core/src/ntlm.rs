//! NTLMv2（MS-NLMP）Type1 / Type3 报文构造。
//!
//! reqwest 不内建 NTLM，这里手写三步握手所需的两条报文：
//! 首次带 Type1 → 服务端 401 返回 Type2（挑战）→ 用 NTLMv2 计算 Type3。
//! 只支持用户名/密码（不支持证书、NTLMv1、会话密钥加密）。

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use hmac::{Hmac, KeyInit, Mac};
use md5::Md5;
use rand::RngExt;

const SIGNATURE: &[u8] = b"NTLMSSP\0";
const TYPE_NEGOTIATE: u32 = 1;
const TYPE_CHALLENGE: u32 = 2;
const TYPE_AUTHENTICATE: u32 = 3;

/// UNICODE | OEM | REQUEST_TARGET | NTLM | ALWAYS_SIGN | EXTENDED_SESSIONSECURITY
const FLAGS_TYPE1: u32 = 0x0008_8207;
/// 同上 + TARGET_INFO | VERSION | 128 | 56
const FLAGS_TYPE3: u32 = 0xA288_8201;

// ---------------------------------------------------------------- MD4

/// RFC 1320 MD4。只为 NTLM 的 NT 哈希服务，所以放在这里而不是引第三方 crate
/// （md4 0.10 与 hmac 0.13 的 digest 版本不兼容）。
pub fn md4(data: &[u8]) -> [u8; 16] {
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    let mut state: [u32; 4] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    for chunk in msg.chunks(64) {
        let mut x = [0u32; 16];
        for (i, slot) in x.iter_mut().enumerate() {
            *slot = u32::from_le_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        let (mut a, mut b, mut c, mut d) = (state[0], state[1], state[2], state[3]);
        let f = |x: u32, y: u32, z: u32| (x & y) | (!x & z);
        let g = |x: u32, y: u32, z: u32| (x & y) | (x & z) | (y & z);
        let h = |x: u32, y: u32, z: u32| x ^ y ^ z;

        for i in 0..4 {
            let k = i * 4;
            a = a.wrapping_add(f(b, c, d)).wrapping_add(x[k]).rotate_left(3);
            d = d.wrapping_add(f(a, b, c)).wrapping_add(x[k + 1]).rotate_left(7);
            c = c.wrapping_add(f(d, a, b)).wrapping_add(x[k + 2]).rotate_left(11);
            b = b.wrapping_add(f(c, d, a)).wrapping_add(x[k + 3]).rotate_left(19);
        }
        for i in 0..4 {
            a = a
                .wrapping_add(g(b, c, d))
                .wrapping_add(x[i])
                .wrapping_add(0x5a82_7999)
                .rotate_left(3);
            d = d
                .wrapping_add(g(a, b, c))
                .wrapping_add(x[i + 4])
                .wrapping_add(0x5a82_7999)
                .rotate_left(5);
            c = c
                .wrapping_add(g(d, a, b))
                .wrapping_add(x[i + 8])
                .wrapping_add(0x5a82_7999)
                .rotate_left(9);
            b = b
                .wrapping_add(g(c, d, a))
                .wrapping_add(x[i + 12])
                .wrapping_add(0x5a82_7999)
                .rotate_left(13);
        }
        const ORDER: [usize; 16] = [0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15];
        for group in 0..4 {
            let o = &ORDER[group * 4..group * 4 + 4];
            a = a
                .wrapping_add(h(b, c, d))
                .wrapping_add(x[o[0]])
                .wrapping_add(0x6ed9_eba1)
                .rotate_left(3);
            d = d
                .wrapping_add(h(a, b, c))
                .wrapping_add(x[o[1]])
                .wrapping_add(0x6ed9_eba1)
                .rotate_left(9);
            c = c
                .wrapping_add(h(d, a, b))
                .wrapping_add(x[o[2]])
                .wrapping_add(0x6ed9_eba1)
                .rotate_left(11);
            b = b
                .wrapping_add(h(c, d, a))
                .wrapping_add(x[o[3]])
                .wrapping_add(0x6ed9_eba1)
                .rotate_left(15);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
    }
    let mut out = [0u8; 16];
    for (i, word) in state.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    out
}

fn utf16le(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
}

fn hmac_md5(key: &[u8], data: &[u8]) -> [u8; 16] {
    let mut mac = Hmac::<Md5>::new_from_slice(key).expect("hmac key");
    mac.update(data);
    let out = mac.finalize().into_bytes();
    let mut buf = [0u8; 16];
    buf.copy_from_slice(&out);
    buf
}

/// NT 哈希 = MD4(UTF-16LE(password))
fn nt_hash(password: &str) -> [u8; 16] {
    md4(&utf16le(password))
}

fn windows_filetime() -> u64 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    (secs + 11_644_473_600) * 10_000_000
}

// ---------------------------------------------------------------- messages

fn push_secbuf(out: &mut Vec<u8>, len: usize, offset: usize) {
    out.extend_from_slice(&(len as u16).to_le_bytes());
    out.extend_from_slice(&(len as u16).to_le_bytes());
    out.extend_from_slice(&(offset as u32).to_le_bytes());
}

/// Type1（NEGOTIATE），返回可直接放进 `Authorization: NTLM <...>` 的值。
pub fn negotiate() -> String {
    let mut msg = Vec::with_capacity(32);
    msg.extend_from_slice(SIGNATURE);
    msg.extend_from_slice(&TYPE_NEGOTIATE.to_le_bytes());
    msg.extend_from_slice(&FLAGS_TYPE1.to_le_bytes());
    // DomainNameFields + WorkstationFields 都为 0 长度
    push_secbuf(&mut msg, 0, 32);
    push_secbuf(&mut msg, 0, 32);
    B64.encode(&msg)
}

/// Type2（CHALLENGE）里我们需要的字段。
pub struct Challenge {
    pub server_challenge: [u8; 8],
    pub target_info: Vec<u8>,
}

pub fn parse_challenge(message_b64: &str) -> Result<Challenge, String> {
    let raw = B64
        .decode(message_b64.trim())
        .map_err(|e| format!("NTLM 挑战不是合法 base64：{e}"))?;
    if raw.len() < 32 || &raw[0..8] != SIGNATURE {
        return Err("NTLM 挑战报文非法（缺少 NTLMSSP 头）".into());
    }
    let msg_type = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]);
    if msg_type != TYPE_CHALLENGE {
        return Err(format!("NTLM 期望 Type2 挑战，收到 Type{msg_type}"));
    }
    let mut server_challenge = [0u8; 8];
    server_challenge.copy_from_slice(&raw[24..32]);

    // TargetInfoFields 在 40..48
    let mut target_info = Vec::new();
    if raw.len() >= 48 {
        let len = u16::from_le_bytes([raw[40], raw[41]]) as usize;
        let offset = u32::from_le_bytes([raw[44], raw[45], raw[46], raw[47]]) as usize;
        if len > 0 && offset + len <= raw.len() {
            target_info = raw[offset..offset + len].to_vec();
        }
    }
    Ok(Challenge {
        server_challenge,
        target_info,
    })
}

/// 从 `WWW-Authenticate: NTLM <base64>` 里取出 Type2；裸 `NTLM` 返回 None。
pub fn challenge_value(header: &str) -> Option<String> {
    let rest = header.trim();
    let rest = rest
        .strip_prefix("NTLM ")
        .or_else(|| rest.strip_prefix("NTLM\t"))
        .or_else(|| rest.strip_prefix("ntlm "))
        .unwrap_or("");
    let value = rest.trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

pub fn is_ntlm_challenge(header: &str) -> bool {
    header
        .trim()
        .to_ascii_uppercase()
        .starts_with("NTLM")
}

/// Type3（AUTHENTICATE）。
pub fn authenticate(
    challenge_b64: &str,
    username: &str,
    password: &str,
    domain: &str,
) -> Result<String, String> {
    if username.is_empty() {
        return Err("NTLM：username 为空".into());
    }
    // `DOMAIN\user` 写反了也认：域为空时从用户名里拆
    let (domain, username) = match (domain.is_empty(), username.split_once('\\')) {
        (true, Some((d, u))) => (d.to_string(), u.to_string()),
        _ => (domain.to_string(), username.to_string()),
    };
    let challenge = parse_challenge(challenge_b64)?;

    let nt = nt_hash(password);
    let mut client_challenge = [0u8; 8];
    rand::rng().fill(&mut client_challenge);

    // NTLMv2 blob（MS-NLMP 3.1.5.1.2）
    let mut blob: Vec<u8> = Vec::new();
    blob.extend_from_slice(&[0x01, 0x01, 0x00, 0x00]);
    blob.extend_from_slice(&[0u8; 4]);
    blob.extend_from_slice(&windows_filetime().to_le_bytes());
    blob.extend_from_slice(&client_challenge);
    blob.extend_from_slice(&[0u8; 4]);
    blob.extend_from_slice(&challenge.target_info);
    blob.extend_from_slice(&[0u8; 4]);

    let mut proof_input = Vec::new();
    proof_input.extend_from_slice(&challenge.server_challenge);
    proof_input.extend_from_slice(&blob);
    let nt_proof = hmac_md5(&nt, &proof_input);
    let mut nt_response = nt_proof.to_vec();
    nt_response.extend_from_slice(&blob);

    let mut lm_input = Vec::new();
    lm_input.extend_from_slice(&challenge.server_challenge);
    lm_input.extend_from_slice(&client_challenge);
    let lm_proof = hmac_md5(&nt, &lm_input);
    let mut lm_response = lm_proof.to_vec();
    lm_response.extend_from_slice(&client_challenge);

    let domain_bytes = utf16le(&domain);
    let user_bytes = utf16le(&username);
    let workstation_bytes = utf16le("");

    const HEADER_LEN: usize = 64 + 8; // 固定头 + Version
    let domain_off = HEADER_LEN;
    let user_off = domain_off + domain_bytes.len();
    let workstation_off = user_off + user_bytes.len();
    let lm_off = workstation_off + workstation_bytes.len();
    let nt_off = lm_off + lm_response.len();

    let mut msg = Vec::with_capacity(nt_off + nt_response.len());
    msg.extend_from_slice(SIGNATURE);
    msg.extend_from_slice(&TYPE_AUTHENTICATE.to_le_bytes());
    push_secbuf(&mut msg, lm_response.len(), lm_off);
    push_secbuf(&mut msg, nt_response.len(), nt_off);
    push_secbuf(&mut msg, domain_bytes.len(), domain_off);
    push_secbuf(&mut msg, user_bytes.len(), user_off);
    push_secbuf(&mut msg, workstation_bytes.len(), workstation_off);
    push_secbuf(&mut msg, 0, nt_off + nt_response.len());
    msg.extend_from_slice(&FLAGS_TYPE3.to_le_bytes());
    // Version: 10.0 build 19041
    msg.extend_from_slice(&[10, 0, 0x9b, 0x3e, 0, 0, 0, 0x0f]);

    msg.extend_from_slice(&domain_bytes);
    msg.extend_from_slice(&user_bytes);
    msg.extend_from_slice(&workstation_bytes);
    msg.extend_from_slice(&lm_response);
    msg.extend_from_slice(&nt_response);
    Ok(B64.encode(&msg))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn md4_matches_rfc1320_vectors() {
        assert_eq!(hex(&md4(b"")), "31d6cfe0d16ae931b73c59d7e0c089c0");
        assert_eq!(hex(&md4(b"a")), "bde52cb31de33e46245e05fbdbd6fb24");
        assert_eq!(hex(&md4(b"abc")), "a448017aaf21d8525fc10ae87aa6729d");
        assert_eq!(
            hex(&md4(b"message digest")),
            "d9130a8164549fe818874806e1c7014b"
        );
        assert_eq!(
            hex(&md4(b"abcdefghijklmnopqrstuvwxyz")),
            "d79e1c308aa5bbcdeea8ed63df412da9"
        );
        assert_eq!(
            hex(&md4(
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789"
            )),
            "043f8582f241db351ce627e153e7f0e4"
        );
        assert_eq!(
            hex(&md4(b"12345678901234567890123456789012345678901234567890123456789012345678901234567890")),
            "e33b4ddc9c38f2199c3e7b164fcc0536"
        );
    }

    #[test]
    fn nt_hash_of_password_is_stable() {
        // 公开向量：password → 8846f7eaee8fb117ad06bdd830b7586c
        assert_eq!(hex(&nt_hash("password")), "8846f7eaee8fb117ad06bdd830b7586c");
    }

    #[test]
    fn negotiate_has_expected_header() {
        let value = negotiate();
        let raw = B64.decode(value).unwrap();
        assert_eq!(&raw[0..8], b"NTLMSSP\0");
        assert_eq!(u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]), 1);
    }

    #[test]
    fn challenge_parser_reads_server_challenge_and_target_info() {
        let mut msg = Vec::new();
        msg.extend_from_slice(b"NTLMSSP\0");
        msg.extend_from_slice(&2u32.to_le_bytes());
        msg.extend_from_slice(&[0u8; 8]); // target name 空
        msg.extend_from_slice(&0xA288_8201u32.to_le_bytes());
        msg.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]); // server challenge
        msg.extend_from_slice(&[0u8; 8]); // reserved
        let info: [u8; 4] = [2, 0, 0, 0];
        let offset = msg.len() + 8;
        msg.extend_from_slice(&(info.len() as u16).to_le_bytes());
        msg.extend_from_slice(&(info.len() as u16).to_le_bytes());
        msg.extend_from_slice(&(offset as u32).to_le_bytes());
        msg.extend_from_slice(&info);
        let parsed = parse_challenge(&B64.encode(&msg)).unwrap();
        assert_eq!(parsed.server_challenge, [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(parsed.target_info, info.to_vec());
    }

    #[test]
    fn authenticate_message_layout_is_consistent() {
        let mut msg = Vec::new();
        msg.extend_from_slice(b"NTLMSSP\0");
        msg.extend_from_slice(&2u32.to_le_bytes());
        msg.extend_from_slice(&[0u8; 8]);
        msg.extend_from_slice(&0xA288_8201u32.to_le_bytes());
        msg.extend_from_slice(&[9u8; 8]);
        msg.extend_from_slice(&[0u8; 8]);
        let challenge = B64.encode(&msg);

        let out = B64
            .decode(authenticate(&challenge, "user", "password", "DOMAIN").unwrap())
            .unwrap();
        assert_eq!(&out[0..8], b"NTLMSSP\0");
        assert_eq!(u32::from_le_bytes([out[8], out[9], out[10], out[11]]), 3);
        // 各 secbuf 的 offset 必须落在报文内，且长度自洽
        for base in [12usize, 20, 28, 36, 44] {
            let len = u16::from_le_bytes([out[base], out[base + 1]]) as usize;
            let off = u32::from_le_bytes([
                out[base + 4],
                out[base + 5],
                out[base + 6],
                out[base + 7],
            ]) as usize;
            assert!(off + len <= out.len(), "secbuf {base} 越界");
        }
        // 用户名/域名以 UTF-16LE 出现在报文里
        assert!(out.windows(8).any(|w| w == "user".encode_utf16().flat_map(|u| u.to_le_bytes()).collect::<Vec<u8>>()));
    }
}
