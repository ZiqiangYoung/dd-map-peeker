use std::collections::BTreeSet;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};

use qrcode::{Color, QrCode};

/// Discover non-loopback local IPv4 addresses ordered with primary default-route LAN IP first.
pub fn detect_lan_ipv4s() -> Vec<Ipv4Addr> {
    let mut ordered = Vec::new();
    let mut seen = BTreeSet::new();

    for target in ["192.168.1.1:80", "10.0.0.1:80", "8.8.8.8:80"] {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0")
            && sock.connect(target).is_ok()
            && let Ok(local) = sock.local_addr()
            && let IpAddr::V4(ip) = local.ip()
            && is_usable_lan_ip(ip)
            && seen.insert(ip)
        {
            ordered.push(ip);
        }
    }

    if let Ok(content) = fs::read_to_string("/proc/net/fib_trie") {
        let mut rest = Vec::new();
        let mut last_ip: Option<Ipv4Addr> = None;
        for line in content.lines() {
            let t = line.trim();
            if let Some(ip_str) = t.strip_prefix("|-- ") {
                last_ip = ip_str.parse::<Ipv4Addr>().ok();
            } else if t.contains("/32 host LOCAL")
                && let Some(ip) = last_ip
                && is_usable_lan_ip(ip)
                && seen.insert(ip)
            {
                rest.push(ip);
            }
        }
        rest.sort_by_key(|ip| lan_priority(*ip));
        ordered.extend(rest);
    }

    ordered
}

fn is_usable_lan_ip(ip: Ipv4Addr) -> bool {
    !ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local() && !ip.is_multicast()
}

fn lan_priority(ip: Ipv4Addr) -> u8 {
    let [a, b, _, _] = ip.octets();
    if a == 192 && b == 168 {
        0
    } else if a == 10 {
        1
    } else if a == 172 && (16..=31).contains(&b) {
        2
    } else {
        3
    }
}

/// Render a compact, high-contrast Unicode half-block QR code for terminal scanning.
pub fn render_terminal_qr(url: &str) -> Option<String> {
    let code = QrCode::new(url.as_bytes()).ok()?;
    let width = code.width();
    let quiet = 1isize;
    let total = width as isize + quiet * 2;

    let is_dark = |x: isize, y: isize| -> bool {
        if x < 0 || y < 0 || x >= width as isize || y >= width as isize {
            false
        } else {
            code[(x as usize, y as usize)] == Color::Dark
        }
    };

    let mut out = String::new();
    let mut y = -quiet;
    while y < width as isize + quiet {
        out.push_str("  ");
        for x in -quiet..(width as isize + quiet) {
            let top_light = !is_dark(x, y);
            let bot_light = if y + 1 < total - quiet {
                !is_dark(x, y + 1)
            } else {
                true
            };
            let ch = match (top_light, bot_light) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            };
            out.push(ch);
        }
        out.push('\n');
        y += 2;
    }
    Some(out)
}
