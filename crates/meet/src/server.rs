//! The server's side: who is there, who looks for whom, and whose packets go where.
use crate::limit::{Bucket, Circle, Fair, Slots, circles};
use crate::rules::Rules;
use crate::seal::{self, OPEN, HELLO, Own, RELAY, Seal, TALK, TO, Ticket, UNKNOWN, random};
use crate::words::{Hear, How, Listed, PAGE, Say, Tag, tag};
use crate::{KNOCK_LEN, LARGEST, MOST_LISTED};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};

/// Without a sign of life for this long, somebody is gone. Launchers say something
/// every five seconds.
const GONE: u64 = 20_000;
/// A host who has not answered a guest for this long gets only few packets of him.
const QUIET: u64 = 10_000;

/// What a packet takes of the line that the server's owner pays for: every one has a head
/// of the internet's own, and the game's packets are small.
fn size(to: SocketAddr, bytes: usize) -> f32 { (bytes + if to.is_ipv4() { 28 } else { 48 }) as f32 }

/// The shortest sealed message: head, kind, number and seal.
const SHORTEST: usize = 17 + 5 + 16;

/// What one server gives. "One address" is one of the older kind, which hundreds of a
/// provider's customers may share. A home's network of the newer kind belongs to one
/// home and gets less; see `Limits::most` for that and for whole neighbourhoods.
pub struct Limits {
    pub talkers: usize,
    pub talkers_per_address: u32,
    pub games_per_address: u32,
    pub listed_per_address: u32,
    pub guests_per_game: usize,
    pub guests_per_game_and_address: usize,
    /// Places at the server that guests from the public list leave to those with an invite.
    pub kept_for_friends: usize,
    /// New talks per second altogether: each costs about 0.2 ms of the processor.
    pub openings: f32,
    /// Bytes per second from one guest to the host or back; at once twice as many. A game
    /// needs about 10,000.
    pub each_way: f32,
    /// Bytes per second altogether.
    pub all: f32,
}
impl Default for Limits {
    fn default() -> Self { Self { talkers: 20_000, talkers_per_address: 512, games_per_address: 128, listed_per_address: 16, guests_per_game: 40, guests_per_game_and_address: 16, kept_for_friends: 16, openings: 1000.0, each_way: 50_000.0, all: 12_500_000.0 } }
}
impl Limits {
    /// Most talkers, games and entries in the list from one circle of addresses. No
    /// owner of addresses gets more than a quarter of the server.
    fn most(&self, c: Circle) -> [u32; 3] {
        let one = [self.talkers_per_address, self.games_per_address, self.listed_per_address];
        let quarter = [self.talkers as u32 / 4, self.talkers as u32 / 4, MOST_LISTED as u32 / 4];
        match (c.1, c.0.is_ipv4()) {
            (0, true) => one,
            (0, false) => [one[0].min(64), one[1].min(16), one[2].min(4)],
            (1, true) => [one[0] * 2, one[1] * 2, one[2] * 2],
            (1, false) => [one[0], one[1].min(64), one[2].min(8)],
            _ => quarter,
        }
    }
}
/// Which of the three is counted.
const TALKERS: usize = 0;
const GAMES: usize = 1;
const LISTED: usize = 2;

/// Between a host and one guest.
struct Channel { guest: Ticket, at: SocketAddr, from: IpAddr, answered: Option<u64>, /** Has come from the public list. */ stranger: bool, few: Bucket, up: Bucket, down: Bucket }
struct Game { key: [u8; 32], tags: Vec<Tag>, public: Option<(u64, Listed)>, /** Tags that were meant for the public list, also if the game is not in it (any more). */ strange: Vec<Tag>, channels: HashMap<u32, Channel> }
enum Role {
    /// Has not said yet what it wants, or only reads the list.
    Nobody,
    Host(Game),
    Guest { host: Ticket, channel: u32 },
}
struct Talker { at: SocketAddr, key: [u8; 32], seal: Seal, heard: u64, says: Bucket, role: Role }

/// How many there are of each circle of addresses.
#[derive(Default)]
struct Many(HashMap<Circle, [u32; 3]>);
impl Many {
    fn room(&self, l: &Limits, ip: IpAddr, what: usize) -> bool { circles(ip).iter().all(|c| self.0.get(c).map_or(0, |m| m[what]) < l.most(*c)[what]) }
    fn one_more(&mut self, ip: IpAddr, what: usize) { for c in circles(ip) { self.0.entry(c).or_default()[what] += 1; } }
    fn one_less(&mut self, ip: IpAddr, what: usize) { for c in circles(ip) { if let Some(m) = self.0.get_mut(&c) { m[what] -= 1; if *m == [0; 3] { self.0.remove(&c); } } } }
}

/// Only sums: what the program prints.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts { pub talkers: usize, pub games: usize, pub listed: usize, pub guests: usize, pub passed: u64, pub bytes: u64, pub refused: u64, pub punches: u64 }

pub struct Server {
    limits: Limits,
    own: Own,
    talkers: HashMap<Ticket, Talker>,
    games: HashMap<([u8; 32], Tag), Ticket>,
    /// The newest last.
    listed: BTreeMap<u64, Ticket>,
    next: u64,
    /// The order in which the list is read, when it was made, and whether that is long ago.
    order: Vec<Ticket>,
    sorted: u64,
    stale: bool,
    many: Many,
    rules: Rules,
    /// New in the list since `new_games` was called: name and address.
    news: Vec<(String, IpAddr)>,
    /// Answers to openings, in case one got lost.
    answers: HashMap<seal::Number, (SocketAddr, Vec<u8>)>,
    ages: VecDeque<(u64, seal::Number)>,
    /// First words, by address. So many that nobody can easily use them up in the name of a
    /// player. The answer is less than half as long as the question: a poor weapon.
    hellos: Slots,
    opens: Fair,
    unknowns: Slots,
    reads: Fair,
    openings: Bucket,
    sends: Fair,
    traffic: Bucket,
    counts: Counts,
}

/// A home has a whole block of the newer addresses.
fn sender(ip: IpAddr) -> IpAddr { circles(ip)[0].0 }
/// By this a host can tell that two guests come from the same home, but not from which:
/// the first half of a channel's number. One customer's whole network counts as one. Every
/// host is told other numbers.
fn home(host: &[u8; 32], ip: IpAddr) -> u32 {
    let IpAddr::V6(c) = (match circles(ip)[usize::from(ip.is_ipv6())].0 { IpAddr::V4(i) => i.to_ipv6_mapped().into(), v6 => v6 }) else { unreachable!() };
    let h = seal::hmac(host, &c.octets());
    u32::from(u16::from_le_bytes([h[0], h[1]])) << 16
}

impl Default for Server { fn default() -> Self { Self::new(Limits::default()) } }
impl Server {
    pub fn new(l: Limits) -> Self {
        Self {
            own: Own::default(), talkers: HashMap::new(), games: HashMap::new(), listed: BTreeMap::new(), next: 0, order: Vec::new(), sorted: 0, stale: false, many: Many::default(), rules: Rules::default(), news: Vec::new(), answers: HashMap::new(), ages: VecDeque::new(),
            hellos: Slots::new(2000.0, 2000.0), unknowns: Slots::new(20.0, 100.0),
            opens: Fair::new((40.0, 200.0), (20.0, 100.0), (100.0, 400.0), (l.openings / 4.0, l.openings / 4.0)),
            reads: Fair::new((100.0, 800.0), (40.0, 400.0), (200.0, 1600.0), (2000.0, 8000.0)),
            sends: Fair::new((l.all / 4.0, l.all / 4.0), (l.all / 8.0, l.all / 8.0), (l.all / 4.0, l.all / 4.0), (l.all / 4.0, l.all / 4.0)),
            openings: Bucket::new(l.openings, l.openings), traffic: Bucket::new(l.all, l.all), counts: Counts::default(), limits: l,
        }
    }
    pub fn counts(&self) -> Counts { Counts { talkers: self.talkers.len(), games: self.talkers.values().filter(|t| matches!(t.role, Role::Host(_))).count(), listed: self.listed.len(), guests: self.talkers.values().filter(|t| matches!(t.role, Role::Guest { .. })).count(), ..self.counts } }

    /// A packet has come; `out` sends the answers. `now` in milliseconds.
    pub fn packet(&mut self, now: u64, from: SocketAddr, p: &[u8], out: &mut impl FnMut(SocketAddr, &[u8])) {
        match p.first() {
            Some(&RELAY) => self.pass(now, from, p, out),
            Some(&TALK) => {
                let Some(ticket) = seal::ticket(p).filter(|_| p.len() >= SHORTEST) else { return };
                let Some(t) = self.talkers.get_mut(&ticket).filter(|t| t.at == from) else { return self.unknown(now, from, ticket, p.len(), out) };
                if !t.says.take(now) { self.counts.refused += 1; return; }
                let Some((n, say)) = t.seal.open(p).and_then(|b| Say::read(&b)) else { return };
                t.heard = now;
                self.said(now, ticket, n, say, out);
            }
            Some(&HELLO) => {
                let Some(a) = self.own.answer(now, from, p).filter(|_| !self.rules.bad_address(from.ip())) else { return };
                if self.hellos.take(sender(from.ip()), now) && self.spare(from, a.len(), now) { out(from, &a); } else { self.counts.refused += 1; }
            }
            Some(&OPEN) => self.open(now, from, p, out),
            _ => {}
        }
    }
    /// Whether there is room for an answer to somebody who may be anybody. The games go first.
    fn spare(&mut self, to: SocketAddr, bytes: usize, now: u64) -> bool { self.traffic.take_above(self.limits.all / 2.0, size(to, bytes), now) }
    /// Never larger than the question.
    fn unknown(&mut self, now: u64, from: SocketAddr, ticket: Ticket, asked: usize, out: &mut impl FnMut(SocketAddr, &[u8])) {
        if asked >= 9 && self.unknowns.take(sender(from.ip()), now) && self.spare(from, 9, now) { out(from, &[&[UNKNOWN], &ticket.to_le_bytes()[..]].concat()); }
    }

    fn open(&mut self, now: u64, from: SocketAddr, p: &[u8], out: &mut impl FnMut(SocketAddr, &[u8])) {
        if !self.own.cookie_fits(now, from, p) { return; }
        let number = p[2..10].try_into().unwrap();
        if let Some((_, a)) = self.answers.get(&number).filter(|a| a.0 == from) { self.traffic.use_up(size(from, a.len()), now); return out(from, a); }
        let ip = from.ip();
        if self.rules.bad_address(ip) || self.talkers.len() >= self.limits.talkers || !self.many.room(&self.limits, ip, TALKERS) || !self.opens.take(ip, 1.0, now) || !self.openings.take(now) { self.counts.refused += 1; return; }
        let ticket = u64::from_le_bytes(random());
        let Some((key, answer, seal)) = self.own.open(p, ticket) else { return };
        self.many.one_more(ip, TALKERS);
        self.traffic.use_up(size(from, answer.len()), now);
        out(from, &answer);
        self.answers.insert(number, (from, answer));
        self.ages.push_back((now, number));
        self.talkers.insert(ticket, Talker { at: from, key, seal, heard: now, says: Bucket::new(20.0, 60.0), role: Role::Nobody });
    }

    fn tell(&mut self, now: u64, to: Ticket, n: u32, what: &Hear, out: &mut impl FnMut(SocketAddr, &[u8])) {
        if let Some(t) = self.talkers.get_mut(&to) { let p = t.seal.seal(&what.write(n)); self.traffic.use_up(size(t.at, p.len()), now); out(t.at, &p); }
    }
    fn said(&mut self, now: u64, me: Ticket, n: u32, say: Say, out: &mut impl FnMut(SocketAddr, &[u8])) {
        match say {
            Say::Host { tags, public } => { let how = self.host(me, tags, public); self.tell(now, me, n, &Hear::Now(how), out); }
            Say::Guest { host, tag } => { let how = self.guest(now, me, (host, tag)); self.tell(now, me, n, &Hear::Now(how), out); }
            Say::List { from } => {
                // The games' packets go first.
                let Some(at) = self.talkers.get(&me).map(|t| t.at.ip()) else { return };
                if !self.reads.take(at, 1.0, now) || !self.traffic.has(self.limits.all / 2.0, now) { self.counts.refused += 1; return self.tell(now, me, n, &Hear::Later, out); }
                if from == 0 && self.stale && now >= self.sorted + 100 { self.sort(now); }
                let games: Vec<Listed> = self.order.iter().skip(from.into()).take(PAGE).filter_map(|t| match &self.talkers.get(t)?.role { Role::Host(g) => g.public.as_ref().map(|p| p.1.clone()), _ => None }).collect();
                self.tell(now, me, n, &Hear::Games { from, all: self.order.len() as u16, games }, out);
            }
            Say::Punch { channel } => {
                let Some(Talker { role: Role::Host(g), at, .. }) = self.talkers.get(&me) else { return };
                let (Some(c), at) = (g.channels.get(&channel), *at) else { return };
                // Only somebody who has been let in learns where the host is.
                if c.answered.is_none() { return; }
                let (guest, there) = (c.guest, c.at);
                // The two kinds of address do not meet.
                if at.is_ipv4() != there.is_ipv4() { return; }
                self.counts.punches += 1;
                self.tell(now, guest, 0, &Hear::Peer { channel: 0, at }, out);
                self.tell(now, me, 0, &Hear::Peer { channel, at: there }, out);
            }
            Say::Drop { channel } => if let Some(Talker { role: Role::Host(g), .. }) = self.talkers.get_mut(&me) && let Some(c) = g.channels.remove(&channel) { self.nobody(c.guest); },
            Say::Bye => self.gone(me),
        }
    }
    fn nobody(&mut self, t: Ticket) { if let Some(t) = self.talkers.get_mut(&t) { t.role = Role::Nobody; } }

    fn host(&mut self, me: Ticket, mut tags: Vec<Tag>, public: Option<Listed>) -> How {
        let Some(t) = self.talkers.get_mut(&me) else { return How::Full };
        let (key, from) = (t.key, t.at.ip());
        if let Role::Guest { .. } = t.role { return How::NotHere; }
        if let Role::Nobody = t.role {
            if !self.many.room(&self.limits, from, GAMES) { self.counts.refused += 1; return How::Full; }
            self.many.one_more(from, GAMES);
            t.role = Role::Host(Game { key, tags: Vec::new(), public: None, strange: Vec::new(), channels: HashMap::new() });
        }
        let Role::Host(g) = &mut t.role else { unreachable!() };
        // The host itself says where it can be found; the key is the one it has proven.
        let public = public.map(|l| Listed { host: key, ..l });
        let wants = public.is_some();
        self.stale = true;
        // Before any rule: who has this secret has it from the list, now or earlier.
        if let Some(t) = public.as_ref().map(|l| tag(&l.secret)) && !g.strange.contains(&t) { g.strange.push(t); }
        g.strange.retain(|t| tags.contains(t));
        let public = public.filter(|l| ![&l.name, &l.map, &l.mode, &l.version].iter().any(|t| self.rules.bad_word(t)));
        match (&mut g.public, public) {
            (Some(old), Some(new)) => old.1 = new,
            (old @ None, Some(new)) if self.many.room(&self.limits, from, LISTED) && self.listed.len() < MOST_LISTED => {
                self.many.one_more(from, LISTED);
                if self.news.len() < 100 { self.news.push((new.name.clone(), from)); }
                self.next += 1;
                self.listed.insert(self.next, me);
                *old = Some((self.next, new));
            }
            (old @ Some(_), None) => { self.listed.remove(&old.take().unwrap().0); self.many.one_less(from, LISTED); }
            _ => {}
        }
        let how = if wants && g.public.is_none() { How::Unlisted } else { How::Fine };
        tags.sort_unstable();
        tags.dedup();
        if g.tags != tags {
            for t in g.tags.iter().filter(|t| !tags.contains(t)) { self.games.remove(&(key, *t)); }
            let new: Vec<Tag> = tags.iter().filter(|t| !g.tags.contains(t)).copied().collect();
            g.tags = tags;
            for t in new {
                // The same host again, from another address: only its owner has the key.
                if let Some(old) = self.games.insert((key, t), me).filter(|o| *o != me) { self.gone(old); }
            }
        }
        how
    }
    fn guest(&mut self, now: u64, me: Ticket, wanted: ([u8; 32], Tag)) -> How {
        let Some(t) = self.talkers.get(&me) else { return How::Full };
        let (at, key) = (t.at, t.key);
        let old = match t.role { Role::Host(_) => return How::NotHere, Role::Guest { host, channel } => Some((host, channel)), Role::Nobody => None };
        let host = self.games.get(&wanted).copied();
        if let Some((h, c)) = old {
            if Some(h) == host { return How::Fine; }
            if let Some(Talker { role: Role::Host(g), .. }) = self.talkers.get_mut(&h) { g.channels.remove(&c); }
            self.nobody(me);
        }
        let Some(host) = host else { return How::NotHere };
        let Some(Talker { role: Role::Host(g), .. }) = self.talkers.get_mut(&host) else { return How::NotHere };
        let from = sender(at.ip());
        // Strangers cannot take all of a public game's places at the server: friends of the
        // host still get in, and the host decides who plays.
        let stranger = g.strange.contains(&wanted.1);
        let (all, kept) = (self.limits.guests_per_game, self.limits.kept_for_friends);
        // The same numbers as before, if the server was restarted meanwhile or the guest's
        // router: then host and guest go on without noticing. The second half of a channel's
        // number comes from the key that the guest uses for this game.
        let home = home(&g.key, at.ip());
        let mut channel = home | u32::from(u16::from_le_bytes([key[0], key[1]])).max(1);
        let same = g.channels.get(&channel).map(|c| c.guest);
        if let Some(old) = same && self.talkers.get(&old).is_some_and(|t| t.key == key) {
            if let Some(Talker { role: Role::Host(g), .. }) = self.talkers.get_mut(&host) { g.channels.remove(&channel); }
            self.nobody(old);
        }
        let Some(Talker { role: Role::Host(g), .. }) = self.talkers.get_mut(&host) else { return How::NotHere };
        let full = |g: &Game| g.channels.len() >= all || stranger && g.channels.values().filter(|c| c.stranger).count() + kept >= all;
        // Who never got an answer from the host makes room, but no friend for a stranger.
        if full(g) && let Some(c) = g.channels.iter().filter(|c| c.1.answered.is_none() && (c.1.stranger || !stranger)).map(|c| (!c.1.stranger, *c.0)).min() { let c = g.channels.remove(&c.1).unwrap(); self.nobody(c.guest); }
        let Some(Talker { role: Role::Host(g), .. }) = self.talkers.get_mut(&host) else { return How::NotHere };
        if full(g) || g.channels.values().filter(|c| c.from == from).count() >= self.limits.guests_per_game_and_address { self.counts.refused += 1; return How::Full; }
        while g.channels.contains_key(&channel) { channel = home | (channel & 0xFFFF) % 0xFFFF + 1; }
        let way = || { let mut b = Bucket::new(self.limits.each_way, self.limits.each_way * 2.0); b.take(now); b };
        g.channels.insert(channel, Channel { guest: me, at, from, answered: None, stranger, few: Bucket::new(5.0, 10.0), up: way(), down: way() });
        self.talkers.get_mut(&me).unwrap().role = Role::Guest { host, channel };
        How::Fine
    }
    fn gone(&mut self, who: Ticket) {
        let Some(t) = self.talkers.remove(&who) else { return };
        let from = t.at.ip();
        self.many.one_less(from, TALKERS);
        match t.role {
            Role::Nobody => {}
            Role::Host(g) => {
                self.many.one_less(from, GAMES);
                if let Some((n, _)) = g.public { self.many.one_less(from, LISTED); self.listed.remove(&n); }
                for t in &g.tags { if self.games.get(&(g.key, *t)) == Some(&who) { self.games.remove(&(g.key, *t)); } }
            }
            Role::Guest { host, channel } => if let Some(Talker { role: Role::Host(g), .. }) = self.talkers.get_mut(&host) { g.channels.remove(&channel); },
        }
    }

    /// Between two sides that both want it: the guest has asked for this host, and
    /// the host answers him.
    fn pass(&mut self, now: u64, from: SocketAddr, p: &[u8], out: &mut impl FnMut(SocketAddr, &[u8])) {
        if p.len() <= TO || p.len() > TO + LARGEST { return; }
        let (ticket, load) = (seal::ticket(p).unwrap(), &p[TO..]);
        let Some(t) = self.talkers.get_mut(&ticket).filter(|t| t.at == from) else { return self.unknown(now, from, ticket, p.len(), out) };
        // Nobody stays because of such a packet: it is not sealed for the server. Launchers
        // say something sealed every few seconds.
        let (to, channel, bytes) = match &mut t.role {
            Role::Host(g) => {
                let n = u32::from_le_bytes(p[9..13].try_into().unwrap());
                let Some(c) = g.channels.get_mut(&n) else { return };
                if !c.down.take_many(size(from, p.len()), now) { self.counts.refused += 1; return; }
                // A refusal of the tunnel is no invitation to go on.
                if load[0] != 3 { c.answered = Some(now); }
                (c.at, 0, load)
            }
            Role::Guest { host, channel } => {
                let (host, n) = (*host, *channel);
                let Some(Talker { role: Role::Host(g), at, .. }) = self.talkers.get_mut(&host) else {
                    // The host has gone or comes from another address now: the guest asks again.
                    self.gone(ticket);
                    return self.unknown(now, from, ticket, p.len(), out);
                };
                let Some(c) = g.channels.get_mut(&n) else { return };
                let ok = match c.answered {
                    // Until then only the tunnel's first packet, which says who has the invite.
                    None => load.len() == KNOCK_LEN && load[0] == 1 && c.few.take(now),
                    Some(t) if now > t + QUIET => c.few.take(now),
                    Some(_) => true,
                };
                if !ok || !c.up.take_many(size(from, p.len()), now) { self.counts.refused += 1; return; }
                (*at, n, load)
            }
            Role::Nobody => return,
        };
        let cost = size(to, seal::FROM + bytes.len());
        if !self.sends.take(from.ip(), cost, now) || !self.traffic.take_many(cost, now) { self.counts.refused += 1; return; }
        self.counts.passed += 1;
        self.counts.bytes += cost as u64;
        let mut b = [0u8; seal::FROM + LARGEST];
        b[0] = RELAY;
        b[1..5].copy_from_slice(&channel.to_le_bytes());
        b[5..5 + bytes.len()].copy_from_slice(bytes);
        out(to, &b[..5 + bytes.len()]);
    }

    /// Call about once a second.
    pub fn tick(&mut self, now: u64) {
        while self.ages.front().is_some_and(|a| a.0 + 10_000 < now) { let (_, n) = self.ages.pop_front().unwrap(); self.answers.remove(&n); }
        let old: Vec<Ticket> = self.talkers.iter().filter(|t| t.1.heard + GONE < now).map(|t| *t.0).collect();
        for t in old { self.gone(t); }
        self.sort(now);
    }
    /// The list for readers. Games with free places first; of these the first of each
    /// address before the second of any, so that one who opens many does not push the
    /// others away; then the fullest, as nobody wants to wait alone; then the newest.
    fn sort(&mut self, now: u64) {
        (self.sorted, self.stale) = (now, false);
        let mut of: HashMap<IpAddr, u32> = HashMap::new();
        let mut all: Vec<_> = self.listed.iter().filter_map(|(n, t)| {
            let Talker { role: Role::Host(Game { public: Some((_, l)), .. }), at, .. } = self.talkers.get(t)? else { return None };
            // Neighbours count together: the second circle.
            let k = of.entry(circles(at.ip())[1].0).or_default();
            *k += 1;
            Some(((l.players >= l.places, *k, std::cmp::Reverse(l.players), std::cmp::Reverse(*n)), *t))
        }).collect();
        all.sort_unstable_by_key(|a| a.0);
        self.order = all.into_iter().map(|a| a.1).collect();
    }
    /// From now on these rules hold, also for those who are here already.
    pub fn set_rules(&mut self, now: u64, r: Rules) {
        self.rules = r;
        let bad: Vec<Ticket> = self.talkers.iter().filter(|t| self.rules.bad_address(t.1.at.ip())).map(|t| *t.0).collect();
        for t in bad { self.gone(t); }
        let bad: Vec<(u64, Ticket)> = self.listed.iter().map(|(n, t)| (*n, *t)).filter(|(_, t)| matches!(&self.talkers.get(t).map(|t| &t.role), Some(Role::Host(Game { public: Some((_, l)), .. })) if [&l.name, &l.map, &l.mode, &l.version].iter().any(|w| self.rules.bad_word(w)))).collect();
        for (n, t) in bad {
            self.listed.remove(&n);
            if let Some(Talker { role: Role::Host(g), at, .. }) = self.talkers.get_mut(&t) { g.public = None; self.many.one_less(at.ip(), LISTED); }
        }
        self.sort(now);
    }
    /// Games that have come into the list since the last call, with the host's address:
    /// for the person who looks after it.
    pub fn new_games(&mut self) -> Vec<(String, IpAddr)> { std::mem::take(&mut self.news) }
}
