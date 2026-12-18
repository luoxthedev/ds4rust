//! Serveur DSU (protocole « Cemuhook », version 1001) : transmet boutons, sticks,
//! pavé tactile et gyroscope aux émulateurs (Cemu, Yuzu, Ryujinx, Dolphin…) en UDP.
//!
//! Protocole et serveur n'utilisent que la bibliothèque standard : testés sur n'importe quel OS.

use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::dualsense::{crc32, Battery, Button, Input, Power};

pub const DEFAULT_PORT: u16 = 26760;
const PROTOCOL_VERSION: u16 = 1001;
const HEADER_LEN: usize = 16;
pub const MSG_VERSION: u32 = 0x10_0000;
pub const MSG_PORTS: u32 = 0x10_0001;
pub const MSG_DATA: u32 = 0x10_0002;
/// Un client qui ne redemande rien pendant ce temps n'est plus servi.
const CLIENT_TIMEOUT: Duration = Duration::from_secs(5);
pub const SLOTS: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Version,
    /// Informations sur les emplacements demandés.
    Ports(Vec<u8>),
    /// Abonnement aux données : tout (flags 0), un emplacement (bit 1) ou une adresse MAC (bit 2).
    Data {
        flags: u8,
        slot: u8,
        mac: [u8; 6],
    },
}

/// Lit une requête d'un client (en-tête « DSUC », CRC vérifié).
pub fn parse_request(buf: &[u8]) -> Option<Request> {
    if buf.len() < HEADER_LEN + 4 || &buf[0..4] != b"DSUC" {
        return None;
    }
    let len = u16::from_le_bytes([buf[6], buf[7]]) as usize;
    if buf.len() < HEADER_LEN + len || len < 4 {
        return None;
    }
    let packet = &buf[..HEADER_LEN + len];
    let crc = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]);
    let mut copy = packet.to_vec();
    copy[8..12].fill(0);
    if crc32(copy) != crc {
        return None;
    }
    let msg = u32::from_le_bytes([buf[16], buf[17], buf[18], buf[19]]);
    let body = &packet[20..];
    match msg {
        MSG_VERSION => Some(Request::Version),
        MSG_PORTS => {
            let count = i32::from_le_bytes(body.get(0..4)?.try_into().ok()?).clamp(0, SLOTS as i32) as usize;
            Some(Request::Ports(body.get(4..4 + count)?.to_vec()))
        }
        MSG_DATA => {
            let flags = *body.first().unwrap_or(&0);
            let slot = *body.get(1).unwrap_or(&0);
            let mut mac = [0u8; 6];
            if let Some(m) = body.get(2..8) {
                mac.copy_from_slice(m);
            }
            Some(Request::Data { flags, slot, mac })
        }
        _ => None,
    }
}

/// Construit un paquet serveur (« DSUS ») avec son CRC.
fn packet(server_id: u32, msg: u32, body: &[u8]) -> Vec<u8> {
    let mut p = Vec::with_capacity(HEADER_LEN + 4 + body.len());
    p.extend_from_slice(b"DSUS");
    p.extend_from_slice(&PROTOCOL_VERSION.to_le_bytes());
    p.extend_from_slice(&((4 + body.len()) as u16).to_le_bytes());
    p.extend_from_slice(&[0; 4]);
    p.extend_from_slice(&server_id.to_le_bytes());
    p.extend_from_slice(&msg.to_le_bytes());
    p.extend_from_slice(body);
    let crc = crc32(p.iter().copied());
    p[8..12].copy_from_slice(&crc.to_le_bytes());
    p
}

/// Ce que le serveur sait d'une manette.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PadInfo {
    pub connected: bool,
    pub usb: bool,
    /// Octet de poids faible en premier (comme le rapport 0x09 de la DualSense).
    pub mac: [u8; 6],
    pub battery: Option<Battery>,
}

fn battery_code(b: Option<Battery>) -> u8 {
    match b {
        None => 0x00,
        Some(b) => match b.power {
            Power::Full => 0xEF,
            Power::Charging => 0xEE,
            Power::Error => 0x00,
            Power::Discharging => match b.percent {
                0..=9 => 0x01,
                10..=24 => 0x02,
                25..=59 => 0x03,
                60..=89 => 0x04,
                _ => 0x05,
            },
        },
    }
}

fn shared_beginning(slot: u8, info: &PadInfo, out: &mut Vec<u8>) {
    out.push(slot);
    out.push(if info.connected { 2 } else { 0 });
    out.push(if info.connected { 2 } else { 0 }); // gyroscope complet
    out.push(match (info.connected, info.usb) {
        (false, _) => 0,
        (true, true) => 1,
        (true, false) => 2,
    });
    // Adresse MAC dans l'ordre d'affichage (octet de poids fort en premier).
    out.extend(info.mac.iter().rev());
    out.push(battery_code(info.battery));
}

pub fn version_packet(server_id: u32) -> Vec<u8> {
    packet(server_id, MSG_VERSION, &PROTOCOL_VERSION.to_le_bytes())
}

pub fn port_info_packet(server_id: u32, slot: u8, info: &PadInfo) -> Vec<u8> {
    let mut body = Vec::with_capacity(12);
    shared_beginning(slot, info, &mut body);
    body.push(0);
    packet(server_id, MSG_PORTS, &body)
}

/// Une image des entrées, prête à être envoyée aux clients.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub input: Input,
    /// Accélération en g et vitesse angulaire en °/s (repère de la DualSense).
    pub accel: [f32; 3],
    pub gyro: [f32; 3],
    pub timestamp_us: u64,
}

pub fn data_packet(server_id: u32, slot: u8, info: &PadInfo, number: u32, f: &Frame) -> Vec<u8> {
    let i = &f.input;
    let p = |b: Button| i.pressed(b);
    let bit = |b: Button, v: u8| if p(b) { v } else { 0 };
    let analog = |b: Button| if p(b) { 255 } else { 0 };
    let mut body = Vec::with_capacity(80);
    shared_beginning(slot, info, &mut body);
    body.push(info.connected as u8);
    body.extend_from_slice(&number.to_le_bytes());
    body.push(
        bit(Button::Left, 0x80)
            | bit(Button::Down, 0x40)
            | bit(Button::Right, 0x20)
            | bit(Button::Up, 0x10)
            | bit(Button::Options, 0x08)
            | bit(Button::R3, 0x04)
            | bit(Button::L3, 0x02)
            | bit(Button::Create, 0x01),
    );
    body.push(
        bit(Button::Triangle, 0x80)
            | bit(Button::Circle, 0x40)
            | bit(Button::Cross, 0x20)
            | bit(Button::Square, 0x10)
            | bit(Button::R1, 0x08)
            | bit(Button::L1, 0x04)
            | if i.r2 > 0 || p(Button::R2) { 0x02 } else { 0 }
            | if i.l2 > 0 || p(Button::L2) { 0x01 } else { 0 },
    );
    body.push(p(Button::Ps) as u8);
    body.push(p(Button::Touchpad) as u8);
    // Sticks : Y positif vers le haut.
    body.extend_from_slice(&[i.lx, 255 - i.ly, i.rx, 255 - i.ry]);
    body.extend_from_slice(&[analog(Button::Left), analog(Button::Down), analog(Button::Right), analog(Button::Up)]);
    body.extend_from_slice(&[
        analog(Button::Triangle),
        analog(Button::Circle),
        analog(Button::Cross),
        analog(Button::Square),
    ]);
    body.extend_from_slice(&[analog(Button::R1), analog(Button::L1), i.r2, i.l2]);
    for t in &i.touch {
        body.push(t.active as u8);
        body.push(t.id);
        body.extend_from_slice(&t.x.to_le_bytes());
        body.extend_from_slice(&t.y.to_le_bytes());
    }
    body.extend_from_slice(&f.timestamp_us.to_le_bytes());
    // Conventions DSU (celles de DS4Windows) : accélération inversée, lacet et roulis inversés.
    for v in [-f.accel[0], -f.accel[1], -f.accel[2], f.gyro[0], -f.gyro[1], -f.gyro[2]] {
        body.extend_from_slice(&v.to_le_bytes());
    }
    packet(server_id, MSG_DATA, &body)
}

#[derive(Clone, Copy, Debug)]
struct Subscription {
    last_seen: Instant,
    /// Tous les emplacements, ou seulement ceux de ce masque.
    all: bool,
    slots: u8,
    macs: [Option<[u8; 6]>; 2],
    number: u32,
}

/// Serveur UDP : un fil reçoit les requêtes ; les fils des manettes publient leurs données.
pub struct Server {
    socket: UdpSocket,
    server_id: u32,
    clients: Mutex<HashMap<SocketAddr, Subscription>>,
    pads: Mutex<[PadInfo; SLOTS]>,
    quit: AtomicBool,
}

impl Server {
    /// Ouvre le port et lance le fil de réception.
    pub fn start(addr: &str, port: u16) -> std::io::Result<Arc<Server>> {
        let socket = UdpSocket::bind((addr, port))?;
        socket.set_read_timeout(Some(Duration::from_millis(500)))?;
        let nanos =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
        let server_id = std::process::id() ^ nanos.rotate_left(8) ^ 0x4453_5552;
        let server = Arc::new(Server {
            socket,
            server_id,
            clients: Mutex::new(HashMap::new()),
            pads: Mutex::new([PadInfo::default(); SLOTS]),
            quit: AtomicBool::new(false),
        });
        let s = server.clone();
        std::thread::Builder::new().name("dsu".into()).spawn(move || s.receive_loop())?;
        Ok(server)
    }

    #[cfg(test)]
    pub fn local_port(&self) -> Option<u16> {
        self.socket.local_addr().ok().map(|a| a.port())
    }

    pub fn stop(&self) {
        self.quit.store(true, Ordering::Release);
    }

    pub fn has_clients(&self) -> bool {
        self.clients.lock().map(|c| !c.is_empty()).unwrap_or(false)
    }

    fn receive_loop(&self) {
        let mut buf = [0u8; 1024];
        while !self.quit.load(Ordering::Acquire) {
            let (n, from) = match self.socket.recv_from(&mut buf) {
                Ok(r) => r,
                Err(_) => {
                    self.expire();
                    continue;
                }
            };
            let Some(req) = parse_request(&buf[..n]) else { continue };
            match req {
                Request::Version => {
                    let _ = self.socket.send_to(&version_packet(self.server_id), from);
                }
                Request::Ports(slots) => {
                    let pads = self.pads.lock().map(|p| *p).unwrap_or_default();
                    for s in slots.into_iter().filter(|&s| (s as usize) < SLOTS) {
                        let _ = self.socket.send_to(&port_info_packet(self.server_id, s, &pads[s as usize]), from);
                    }
                }
                Request::Data { flags, slot, mac } => {
                    if let Ok(mut clients) = self.clients.lock() {
                        let sub = clients.entry(from).or_insert(Subscription {
                            last_seen: Instant::now(),
                            all: false,
                            slots: 0,
                            macs: [None; 2],
                            number: 0,
                        });
                        sub.last_seen = Instant::now();
                        if flags == 0 {
                            sub.all = true;
                        }
                        if flags & 1 != 0 && (slot as usize) < SLOTS {
                            sub.slots |= 1 << slot;
                        }
                        if flags & 2 != 0 {
                            // L'adresse arrive dans l'ordre d'affichage.
                            let mut m = mac;
                            m.reverse();
                            sub.macs = [Some(m), sub.macs[0]];
                        }
                    }
                }
            }
        }
    }

    fn expire(&self) {
        if let Ok(mut clients) = self.clients.lock() {
            clients.retain(|_, s| s.last_seen.elapsed() < CLIENT_TIMEOUT);
        }
    }

    /// Met à jour les informations d'un emplacement (connexion, batterie…).
    pub fn set_pad(&self, slot: usize, info: PadInfo) {
        if let Ok(mut pads) = self.pads.lock() {
            if let Some(p) = pads.get_mut(slot) {
                *p = info;
            }
        }
    }

    /// Envoie une image des entrées aux clients abonnés à cet emplacement.
    pub fn publish(&self, slot: usize, frame: &Frame) {
        if slot >= SLOTS {
            return;
        }
        let info = match self.pads.lock() {
            Ok(p) => p[slot],
            Err(_) => return,
        };
        let Ok(mut clients) = self.clients.lock() else { return };
        clients.retain(|_, s| s.last_seen.elapsed() < CLIENT_TIMEOUT);
        for (addr, sub) in clients.iter_mut() {
            let wanted = sub.all || sub.slots & (1 << slot) != 0 || sub.macs.iter().flatten().any(|m| *m == info.mac);
            if !wanted {
                continue;
            }
            sub.number = sub.number.wrapping_add(1);
            let _ = self.socket.send_to(&data_packet(self.server_id, slot as u8, &info, sub.number, frame), addr);
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dualsense::Touch;

    fn client_packet(msg: u32, body: &[u8]) -> Vec<u8> {
        let mut p = Vec::new();
        p.extend_from_slice(b"DSUC");
        p.extend_from_slice(&PROTOCOL_VERSION.to_le_bytes());
        p.extend_from_slice(&((4 + body.len()) as u16).to_le_bytes());
        p.extend_from_slice(&[0; 4]);
        p.extend_from_slice(&42u32.to_le_bytes());
        p.extend_from_slice(&msg.to_le_bytes());
        p.extend_from_slice(body);
        let crc = crc32(p.iter().copied());
        p[8..12].copy_from_slice(&crc.to_le_bytes());
        p
    }

    #[test]
    fn requests() {
        assert_eq!(parse_request(&client_packet(MSG_VERSION, &[])), Some(Request::Version));
        let mut body = 2i32.to_le_bytes().to_vec();
        body.extend_from_slice(&[0, 3]);
        assert_eq!(parse_request(&client_packet(MSG_PORTS, &body)), Some(Request::Ports(vec![0, 3])));
        let body = [1, 2, 1, 2, 3, 4, 5, 6];
        assert_eq!(
            parse_request(&client_packet(MSG_DATA, &body)),
            Some(Request::Data { flags: 1, slot: 2, mac: [1, 2, 3, 4, 5, 6] })
        );
        let mut bad = client_packet(MSG_VERSION, &[]);
        bad[17] ^= 1;
        assert_eq!(parse_request(&bad), None, "CRC faux");
        assert_eq!(parse_request(b"DSUS0000"), None);
    }

    #[test]
    fn data_packet_layout() {
        let mut input = Input { lx: 10, ly: 0, l2: 77, ..Input::default() };
        input.buttons = Button::Cross.mask() | Button::Up.mask() | Button::Ps.mask();
        input.touch[0] = Touch { active: true, id: 9, x: 1000, y: 500 };
        let frame = Frame { input, accel: [0.0, 1.0, 0.0], gyro: [10.0, 20.0, 30.0], timestamp_us: 123_456 };
        let info = PadInfo {
            connected: true,
            usb: false,
            mac: [6, 5, 4, 3, 2, 1],
            battery: Some(Battery { percent: 70, power: Power::Discharging }),
        };
        let p = data_packet(7, 1, &info, 5, &frame);
        assert_eq!(p.len(), 100);
        assert_eq!(&p[0..4], b"DSUS");
        assert_eq!(u16::from_le_bytes([p[6], p[7]]), 84);
        let mut copy = p.clone();
        copy[8..12].fill(0);
        assert_eq!(crc32(copy), u32::from_le_bytes([p[8], p[9], p[10], p[11]]));
        assert_eq!(u32::from_le_bytes([p[16], p[17], p[18], p[19]]), MSG_DATA);
        let b = &p[20..];
        assert_eq!(&b[0..4], &[1, 2, 2, 2]); // emplacement, connecté, gyro complet, Bluetooth
        assert_eq!(&b[4..10], &[1, 2, 3, 4, 5, 6]);
        assert_eq!(b[10], 0x04);
        assert_eq!(b[11], 1);
        assert_eq!(u32::from_le_bytes([b[12], b[13], b[14], b[15]]), 5);
        assert_eq!(b[16], 0x10, "croix directionnelle : haut");
        assert_eq!(b[17], 0x20 | 0x01, "croix + L2");
        assert_eq!((b[18], b[19]), (1, 0));
        assert_eq!((b[20], b[21]), (10, 255));
        assert_eq!(b[35], 77);
        assert_eq!(&b[36..42], &[1, 9, 0xE8, 0x03, 0xF4, 0x01]);
        assert_eq!(u64::from_le_bytes(b[48..56].try_into().unwrap()), 123_456);
        let f = |at: usize| f32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        assert_eq!((f(56), f(60), f(64)), (-0.0, -1.0, -0.0));
        assert_eq!((f(68), f(72), f(76)), (10.0, -20.0, -30.0));
    }

    #[test]
    fn server_answers_and_streams() {
        let server = Server::start("127.0.0.1", 0).unwrap();
        let port = server.local_port().unwrap();
        server.set_pad(0, PadInfo { connected: true, usb: true, mac: [1, 2, 3, 4, 5, 6], battery: None });
        let client = UdpSocket::bind("127.0.0.1:0").unwrap();
        client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        client.connect(("127.0.0.1", port)).unwrap();
        let mut buf = [0u8; 256];

        client.send(&client_packet(MSG_VERSION, &[])).unwrap();
        let n = client.recv(&mut buf).unwrap();
        assert_eq!(u32::from_le_bytes(buf[16..20].try_into().unwrap()), MSG_VERSION);
        assert_eq!(n, 22);

        let mut body = 1i32.to_le_bytes().to_vec();
        body.push(0);
        client.send(&client_packet(MSG_PORTS, &body)).unwrap();
        let n = client.recv(&mut buf).unwrap();
        assert_eq!((n, buf[20], buf[21], buf[23]), (32, 0, 2, 1));

        client.send(&client_packet(MSG_DATA, &[0, 0, 0, 0, 0, 0, 0, 0])).unwrap();
        // Laisse le fil du serveur enregistrer l'abonnement.
        for _ in 0..50 {
            if server.has_clients() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        server.publish(0, &Frame::default());
        let n = client.recv(&mut buf).unwrap();
        assert_eq!(n, 100);
        assert_eq!(u32::from_le_bytes(buf[16..20].try_into().unwrap()), MSG_DATA);
        server.stop();
    }
}
