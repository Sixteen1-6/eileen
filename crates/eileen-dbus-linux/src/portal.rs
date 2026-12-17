//! [`Request`]: the client side of an xdg-desktop-portal request
//! ([the Request documentation](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Request.html)).
//! A portal call such as `OpenURI` or `Inhibit` answers at once with a request handle, and its
//! outcome arrives later as that request's `Response` signal.
//!
//! The order every caller follows:
//!
//! 1. [`Request::new`] makes a `handle_token` and predicts the handle the portal will give it:
//!    `/org/freedesktop/portal/desktop/request/SENDER/TOKEN`, where `SENDER` is the connection's
//!    unique name without its `:` and with each `.` as `_`.
//! 2. [`Request::responses`] subscribes to `Response` on that handle before the call, as the
//!    documentation asks, so an answer that comes before the call's reply waits in the stream.
//! 3. The caller makes the portal call with [`Request::token`] as its `handle_token` option.
//! 4. [`Request::follow`] reads the reply: it follows the handle the portal names when that is
//!    another (portals before 0.9 ignore the token), and gives the reply's sender.
//! 5. [`Request::answer`] waits for the `Response` from that sender, within the caller's
//!    deadline, and gives its code and results ([`Response`]); [`Request::wait`] gives the code
//!    alone. The answer is a signal, which no method timeout bounds. Past the deadline either
//!    closes the request, which asks the portal to dismiss a dialog it still shows.
//! 6. A request that holds until it is closed, as an inhibition does, ends with
//!    [`close_request`]: `Close`, answered within the connection's method timeout. It takes the
//!    handle alone, so the holder need not keep the [`Request`] and its signal stream.
//!
//! [`Request::call`] takes steps 2 to 4 within what is left of the caller's deadline, and
//! closes the request when that runs out with one the portal may hold: at once when its handle
//! is known, else once the portal's reply names it, by a local task beside the bridge's job
//! that waits a method timeout more for it. A bridge job that drops the call once it is sent,
//! or drops [`Request::answer`]'s wait, has the request closed the same way. Off a bridge job,
//! where no local task can start, a call past its deadline closes the handle the token predicts
//! at once, and a dropped one closes nothing. xdg-desktop-portal makes a request before it
//! replies (docs/wp/WP10-linux.md, Surprises), so a late `Close` dismisses a chooser the portal
//! shows and keeps its choice from opening. It cannot stop an app the portal launches without
//! a chooser, as for a target with a default handler, which it does whether or not the caller
//! still waits; nor reach a request the portal names more than a method timeout after the
//! deadline, as the predicted handle closed then has no request yet; nor one whose `Close` the
//! portal handles before its own thread takes the request's lock (Surprises).
//!
//! Only a `Response` from the connection that answered the call counts. The match rule names the
//! portal, which keeps other connections' broadcasts out on the bus, but the bus delivers a
//! signal addressed to this connection whatever its rules say, and zbus cannot compare the
//! rule's well-known name with a signal's unique sender: [`Request::answer`] checks each sender.
//!
//! The codes are the documentation's: 0 success, 1 cancelled by the user, 2 ended another way.
//! What 2 means (a backend's failure, a target not opened) is the caller's, and so are the
//! results, which each portal documents for its own calls.

use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::time::Instant;
use zbus::message::{Flags, Type};
use zbus::names::{OwnedUniqueName, UniqueName};
use zbus::{Connection, MatchRule, Message, ObjectPath, OwnedObjectPath, OwnedVariant};

use crate::stream::{Signals, subscribe};
use crate::{DbusError, METHOD_TIMEOUT};

/// The portal's bus name.
const PORTAL: &str = "org.freedesktop.portal.Desktop";
/// The interface of a portal request.
const REQUEST: &str = "org.freedesktop.portal.Request";
/// Where the portal keeps its requests: `<prefix>/<sender>/<token>`.
const REQUEST_PREFIX: &str = "/org/freedesktop/portal/desktop/request";
/// What errors name.
const WHAT: &str = "portal request";
/// What a passed deadline names.
const RESPONSE: &str = "portal response";
/// The detail of a wait that the connection's end cut short.
const CLOSED: &str = "the bus connection closed";

/// How long [`Request::close`] may spend sending `Close`: one write to the bus socket, which
/// takes microseconds unless the bus has stopped reading.
pub const CLOSE_GRACE: Duration = Duration::from_millis(100);

/// A portal request's `Response`: its code, and what the portal answered with.
#[derive(Debug, PartialEq)]
pub struct Response {
    /// 0 success, 1 cancelled by the user, 2 ended another way (the module's doc).
    pub code: u32,
    /// The results, by key, as the portal documents them for the call.
    pub results: HashMap<String, OwnedVariant>,
}

/// One portal request: its `handle_token`, its handle, and the subscription to its `Response`.
#[derive(Debug)]
pub struct Request {
    conn: Connection,
    token: String,
    path: OwnedObjectPath,
    responses: Option<Signals>,
}

impl Request {
    /// A new request from `conn`, with a fresh token and the handle the portal will give it.
    /// [`DbusError::Invalid`] when the connection has no unique name, as a peer-to-peer one
    /// has not.
    pub fn new(conn: &Connection) -> Result<Self, DbusError> {
        let unnamed = || DbusError::Invalid {
            what: WHAT,
            detail: "no unique name to make the request's handle from".to_owned(),
        };
        let sender = conn.unique_name().ok_or_else(unnamed)?;
        let token = token();
        let path = request_path(sender.as_str(), &token).ok_or_else(unnamed)?;
        Ok(Self { conn: conn.clone(), token, path, responses: None })
    }

    /// The `handle_token` to pass in the portal call's options: Eileen's prefix, a count that
    /// keeps it unique in the process, and a random part that keeps other clients from guessing
    /// it, as the Request documentation asks.
    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }

    /// The request's handle: the predicted one, or the one [`Self::follow`] took from the reply.
    #[must_use]
    pub fn path(&self) -> &ObjectPath<'_> {
        &self.path
    }

    /// Subscribes to the request's `Response`. Call it before the portal call.
    pub async fn responses(&mut self) -> Result<(), DbusError> {
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(PORTAL)
            .path(self.path.clone())
            .interface(REQUEST)
            .member("Response")
            .build();
        self.responses = Some(subscribe(&self.conn, rule, WHAT).await?);
        Ok(())
    }

    /// Reads the portal call's `reply`: the handle it names, which the request follows when it
    /// is not the predicted one, and the unique name of the connection that sent it, which
    /// [`Self::answer`] and [`Self::wait`] take.
    pub async fn follow(&mut self, reply: &Message) -> Result<OwnedUniqueName, DbusError> {
        let header = reply.header();
        let sender = header.sender().map(|sender| sender.to_owned().into()).ok_or_else(|| {
            DbusError::Invalid { what: WHAT, detail: "the reply has no sender".to_owned() }
        })?;
        let handle: OwnedObjectPath =
            reply.body().deserialize().map_err(|error| DbusError::from_zbus(WHAT, &error))?;
        if handle != self.path {
            // A portal before 0.9 ignores the token and names a handle of its own.
            self.path = handle;
            self.responses().await?;
        }
        Ok(sender)
    }

    /// Subscribes to the request's `Response` ([`Self::responses`]), sends `call`, the portal
    /// call made with [`Self::token`] as its `handle_token`, and reads its reply
    /// ([`Self::follow`]), all within `deadline`, counted from now; errors name `what`. The wait
    /// for the reply keeps the connection's method timeout too, as every call's does. Past
    /// either, the answer is [`DbusError::DeadlineExceeded`] naming `what`, and a request the
    /// portal may hold is closed, as the module's doc says. So is one whose call a bridge job
    /// drops once it is sent.
    pub async fn call(
        &mut self,
        what: &'static str,
        call: Message,
        deadline: Duration,
    ) -> Result<OwnedUniqueName, DbusError> {
        let started = Instant::now();
        let left = || deadline.saturating_sub(started.elapsed());
        let late = || DbusError::DeadlineExceeded { call: what };
        // Nothing reaches the portal before this: past the deadline here, it holds no request.
        let subscribed = async {
            self.responses().await?;
            Reply::to(&self.conn, &call, what).await
        };
        let reply = tokio::time::timeout(left(), subscribed).await.map_err(|_elapsed| late())??;
        let bound = left().min(self.conn.method_timeout().unwrap_or(Duration::MAX));
        // From the send to the reply, a job that drops this has the request closed late.
        let mut pending = Unfinished::new(&self.conn, &self.path, Some(reply));
        let answered = tokio::time::timeout(bound, async {
            self.conn.send(&call).await.map_err(|error| DbusError::from_zbus(what, &error))?;
            pending.armed = true;
            pending.next(what).await
        })
        .await;
        let reply = pending.disarm();
        let Ok(answered) = answered else {
            self.close_once_named(reply).await;
            return Err(late());
        };
        // Its streams take every reply the connection gets: none is left unpolled from here.
        drop(reply);
        let message = answered?;
        // Following a handle of the portal's own subscribes once more: a drop then closes it.
        let named = message.body().deserialize().unwrap_or_else(|_invalid| self.path.clone());
        let pending = Unfinished::armed(&self.conn, named);
        let followed = tokio::time::timeout(left(), self.follow(&message)).await;
        pending.disarm();
        match followed {
            Ok(followed) => followed,
            Err(_elapsed) => {
                self.close().await;
                Err(late())
            }
        }
    }

    /// Closes the request whose call `reply` waits for, once its caller has stopped waiting:
    /// [`late_close`] in a local task beside the bridge's job. Off a bridge job the predicted
    /// handle is closed at once.
    async fn close_once_named(&self, reply: Option<Reply>) {
        if crate::bridge::detach(late_close(self.conn.clone(), self.path.clone(), reply)).is_err() {
            self.close().await;
        }
    }

    /// The code of the first `Response` that `portal` sends within `deadline`: [`Self::answer`]'s
    /// code alone, for a call whose results the caller does not read.
    pub async fn wait(
        &mut self,
        portal: &UniqueName<'_>,
        deadline: Duration,
    ) -> Result<u32, DbusError> {
        self.answer(portal, deadline).await.map(|response| response.code)
    }

    /// The first `Response` that `portal`, the connection that answered the call, sends within
    /// `deadline`; a `Response` from anyone else is passed over. Past the deadline it closes the
    /// request and answers [`DbusError::DeadlineExceeded`], as a bridge job that drops the wait
    /// has it closed too. Without [`Self::responses`] first, [`DbusError::Invalid`].
    pub async fn answer(
        &mut self,
        portal: &UniqueName<'_>,
        deadline: Duration,
    ) -> Result<Response, DbusError> {
        let Some(responses) = self.responses.as_mut() else {
            return Err(DbusError::Invalid {
                what: WHAT,
                detail: "waited without subscribing first".to_owned(),
            });
        };
        let pending = Unfinished::armed(&self.conn, self.path.clone());
        let answered = tokio::time::timeout(deadline, response(responses, portal)).await;
        pending.disarm();
        let Ok(answer) = answered else {
            self.close().await;
            return Err(DbusError::DeadlineExceeded { call: RESPONSE });
        };
        answer
    }

    /// Closes the request, best effort: `Close` is sent without waiting for an answer, within
    /// [`CLOSE_GRACE`]. The portal ends the request and dismisses any dialog it shows; a request
    /// that has already ended is not there to close. [`close_request`] waits for the answer.
    pub async fn close(&self) {
        send_close(&self.conn, &self.path).await;
    }
}

/// Closes a request whose caller has stopped waiting: the handle that the reply `reply` waits
/// for names, once it comes within the connection's method timeout ([`METHOD_TIMEOUT`] on one
/// without), else `predicted`, where a portal that made the request and hung holds it; with no
/// reply to wait for, `predicted` at once. An error reply means the portal made no request, and
/// nothing is closed.
async fn late_close(conn: Connection, predicted: OwnedObjectPath, reply: Option<Reply>) {
    let handle = match reply {
        None => predicted,
        Some(mut reply) => {
            let bound = conn.method_timeout().unwrap_or(METHOD_TIMEOUT);
            match tokio::time::timeout(bound, reply.next(WHAT)).await {
                Ok(Ok(message)) => message.body().deserialize().unwrap_or(predicted),
                Ok(Err(_refused_or_closed)) => return,
                Err(_elapsed) => predicted,
            }
        }
    };
    send_close(&conn, &handle).await;
}

/// A request that its caller may drop while the portal holds it. Armed, its drop closes the
/// request as [`late_close`] does, from a local task beside the bridge's job, since a future
/// cannot send `Close` as it drops; a bridge job's drop, as when its caller's deadline ends
/// first, runs inside the job's scope. Off a bridge job its drop closes nothing.
#[derive(Debug)]
struct Unfinished {
    conn: Connection,
    handle: OwnedObjectPath,
    /// The reply the call waits for, if the call has not had it yet.
    reply: Option<Reply>,
    armed: bool,
}

impl Unfinished {
    /// For the call that `reply` waits for, at the predicted `handle`: armed once it is sent.
    fn new(conn: &Connection, handle: &OwnedObjectPath, reply: Option<Reply>) -> Self {
        Self { conn: conn.clone(), handle: handle.clone(), reply, armed: false }
    }

    /// For the request at `handle`, armed now.
    fn armed(conn: &Connection, handle: OwnedObjectPath) -> Self {
        Self { conn: conn.clone(), handle, reply: None, armed: true }
    }

    /// The reply to the call ([`Reply::next`]).
    async fn next(&mut self, what: &'static str) -> Result<Message, DbusError> {
        let Some(reply) = self.reply.as_mut() else {
            return Err(DbusError::Invalid { what, detail: "no call to wait for".to_owned() });
        };
        reply.next(what).await
    }

    /// Disarms it, and gives back the reply's streams.
    fn disarm(mut self) -> Option<Reply> {
        self.armed = false;
        self.reply.take()
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        if self.armed {
            let handle = std::mem::take(&mut self.handle);
            let task = late_close(self.conn.clone(), handle, self.reply.take());
            let _ignored = crate::bridge::detach(task);
        }
    }
}

/// Sends `Close` to the request at `handle` from `conn` without waiting for an answer, within
/// [`CLOSE_GRACE`].
async fn send_close(conn: &Connection, handle: &OwnedObjectPath) {
    let close = async {
        let message = Message::method_call(handle.clone(), "Close")
            .destination(PORTAL)
            .interface(REQUEST)
            .with_flags(Flags::NO_REPLY_EXPECTED)
            .build(&())?;
        conn.send(&message).await
    };
    let _ignored = tokio::time::timeout(CLOSE_GRACE, close).await;
}

/// The reply to one call sent with `Connection::send`, from streams of the replies the
/// connection receives. zbus's `call_method` ends its wait with the method timeout, past which
/// the reply is dropped; these streams still bring it to [`Request::call`]'s late close. They
/// take every reply, so each is polled until the one awaited comes, then dropped.
#[derive(Debug)]
struct Reply {
    serial: NonZeroU32,
    returns: Signals,
    errors: Signals,
}

impl Reply {
    /// Every method return and error `conn` receives from now on, for the reply to `call`. The
    /// connection filters them itself: zbus asks the bus to match a signal's rules alone.
    async fn to(conn: &Connection, call: &Message, what: &'static str) -> Result<Self, DbusError> {
        let rule = |kind| MatchRule::builder().msg_type(kind).build();
        let returns = subscribe(conn, rule(Type::MethodReturn), what).await?;
        let errors = subscribe(conn, rule(Type::Error), what).await?;
        Ok(Self { serial: call.primary_header().serial_num(), returns, errors })
    }

    /// The reply, or the error it names; [`DbusError::Io`] once the connection has ended.
    async fn next(&mut self, what: &'static str) -> Result<Message, DbusError> {
        loop {
            let message = tokio::select! {
                message = self.returns.next() => message,
                message = self.errors.next() => message,
            };
            let ended = || DbusError::Io { what, detail: CLOSED.to_owned() };
            let message = message.ok_or_else(ended)?;
            if message.header().reply_serial() != Some(self.serial) {
                continue;
            }
            if message.message_type() == Type::Error {
                return Err(DbusError::from_zbus(what, &zbus::Error::from(message)));
            }
            return Ok(message);
        }
    }
}

/// Closes the portal request at `handle` with its `Close`, and waits for the portal's answer
/// within the connection's method timeout, as every method call does: for a request that holds
/// until it is closed, whose end the caller must know. Errors name `what`; a request the portal
/// no longer serves is [`DbusError::NotFound`].
pub async fn close_request(
    conn: &Connection,
    handle: &ObjectPath<'_>,
    what: &'static str,
) -> Result<(), DbusError> {
    conn.call_method(Some(PORTAL), handle, Some(REQUEST), "Close", &())
        .await
        .map(|_reply| ())
        .map_err(|error| DbusError::from_zbus(what, &error))
}

/// The first `Response` in `responses` that `portal` sent.
async fn response(responses: &mut Signals, portal: &UniqueName<'_>) -> Result<Response, DbusError> {
    loop {
        let message = responses
            .next()
            .await
            .ok_or_else(|| DbusError::Io { what: WHAT, detail: CLOSED.to_owned() })?;
        if message.header().sender() != Some(portal) {
            continue;
        }
        let (code, results) =
            message.body().deserialize().map_err(|error| DbusError::from_zbus(RESPONSE, &error))?;
        return Ok(Response { code, results });
    }
}

/// A fresh `handle_token`.
fn token() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let count = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("eileen_{count}_{:016x}", RandomState::new().hash_one(count))
}

/// The handle the portal gives the request `token` from the connection `sender`.
fn request_path(sender: &str, token: &str) -> Option<OwnedObjectPath> {
    let sender = sender.strip_prefix(':').unwrap_or(sender).replace('.', "_");
    OwnedObjectPath::try_from(format!("{REQUEST_PREFIX}/{sender}/{token}")).ok()
}

#[cfg(test)]
mod tests {
    use super::{request_path, token};

    #[test]
    fn the_handle_is_the_sender_and_the_token_under_the_portals_prefix() {
        assert_eq!(
            request_path(":1.42", "eileen_0_ab").unwrap().as_str(),
            "/org/freedesktop/portal/desktop/request/1_42/eileen_0_ab",
            "the unique name without its colon, each dot as an underscore"
        );
    }

    #[test]
    fn tokens_are_unique_and_valid_in_a_path() {
        let (first, second) = (token(), token());
        assert_ne!(first, second, "a count keeps them unique");
        assert!(first.starts_with("eileen_"), "Eileen's prefix: {first}");
        assert!(request_path(":1.7", &first).is_some(), "a valid path element: {first}");
    }
}
