//! The meeting server: how players find and reach each other whose routers let
//! nobody in. A program for a small rented PC, and the other end of its talk for
//! the launcher.
//!
//! Host and guest each talk to the server from the same port with which they later
//! talk to each other. So the server sees where each of them is on the internet. At
//! first it passes their packets along; then it tells both sides where the other one
//! is, both send at the same moment, and their routers take the other's packets for
//! answers. If that does not work, it goes on passing packets.
//!
//! What it passes is sealed between host and guest: it can neither read nor change
//! it. It keeps nothing on a disk. After a restart everybody comes back by himself.
//!
//! Nothing here waits or has a socket: `server::Server` and `client::Client` get
//! packets and the time, and say what is to be sent. `main.rs` is the program.

pub mod client;
pub mod limit;
pub mod rules;
pub mod seal;
pub mod server;
pub mod words;

/// The port of the server, as long as nobody chooses another.
pub const PORT: u16 = 2370;
/// The largest packet that is passed along: the largest of the tunnel.
pub const LARGEST: usize = 1150;
/// Length of the tunnel's first packet, by which a guest shows that he has the invite.
pub const KNOCK_LEN: usize = 262;
/// Most games in the public list.
pub const MOST_LISTED: usize = 1000;
/// So many of them a launcher reads: more than anybody looks through.
pub const MOST_READ: usize = 240;
