//! The loopback endpoint (BUILD.md sections 2.5, 2.12 and 6.4): the HTTP server on 127.0.0.1
//! that takes every Claude session's hooks and the status and control requests. Built so far:
//! [`http`], the parser that refuses anything it does not expect, [`hooks`], the hook routes,
//! bodies and replies, and [`server`], the component that checks each hook's host, session,
//! token and caller and routes it by its session's role. The status and control endpoints and
//! `run\bus.json` follow.

pub mod hooks;
pub mod http;
pub mod server;

#[cfg(test)]
mod tests;
