//! `LocalAuthentication` through the Objective-C runtime: one `LAContext` for each evaluation, the
//! block that hears its outcome, and whether this process belongs to a session with the screen.

use std::ffi::{CStr, c_char, c_void};
use std::marker::PhantomData;
use std::mem;
use std::ptr::{NonNull, null_mut};
use std::sync::Arc;

use eileen_platform::CheckWords;

use crate::person_check::{Evaluation, Fault, Framework, Outcome, Policy, Reply};

type Object = *mut c_void;
type Selector = *mut c_void;

// objc/runtime.h and objc/message.h. The runtime also exports what `@autoreleasepool` and a
// release under ARC compile to.
#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Object;
    fn sel_registerName(name: *const c_char) -> Selector;
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
    fn objc_release(object: Object);
    fn objc_msgSend();
}

// LocalAuthentication/LAError.h. The framework brings Foundation with it.
#[link(name = "LocalAuthentication", kind = "framework")]
unsafe extern "C" {
    static LAErrorDomain: Object;
}

// In libSystem, which every process links: Block.h and bsm/audit.h.
unsafe extern "C" {
    static _NSConcreteStackBlock: [*const c_void; 32];
    fn getaudit_addr(info: *mut AuditInfo, size: i32) -> i32;
}

/// `objc_msgSend` once for each type of method that is called through it, whose object and selector
/// come first. Every call says why its object has the method it names.
macro_rules! messages {
    ($($name:ident: fn($($takes:ty),*) $(-> $gives:ty)?;)*) => {$(
        const $name: unsafe extern "C" fn(Object, Selector $(, $takes)*) $(-> $gives)? = {
            type Method = unsafe extern "C" fn(Object, Selector $(, $takes)*) $(-> $gives)?;
            // SAFETY: a function pointer either way.
            unsafe { mem::transmute::<unsafe extern "C" fn(), Method>(objc_msgSend) }
        };
    )*};
}

messages! {
    DOES: fn();
    GIVES: fn() -> Object;
    GIVES_NUMBER: fn() -> isize;
    GIVES_BOOL: fn() -> u8;
    TAKES: fn(Object);
    TAKES_BOOL: fn(u8);
    TAKES_SECONDS: fn(f64);
    TAKES_BYTES: fn(*const u8, usize, usize) -> Object;
    LOOKS_UP: fn(Object) -> Object;
    COMPARES: fn(Object) -> u8;
    CAN_EVALUATE: fn(isize, *mut Object) -> u8;
    EVALUATES: fn(isize, Object, *const Block<'_>);
}

fn class(name: &CStr) -> Option<Object> {
    // SAFETY: a C string; linking the framework loaded its classes and Foundation's.
    let class = unsafe { objc_getClass(name.as_ptr()) };
    (!class.is_null()).then_some(class)
}

fn method(name: &CStr) -> Selector {
    // SAFETY: a C string, which the runtime copies.
    unsafe { sel_registerName(name.as_ptr()) }
}

/// One reference to an object, given back when this goes.
struct Owned(NonNull<c_void>);

impl Owned {
    /// Takes over the reference that came with `object`, or `None` for nil.
    fn new(object: Object) -> Option<Self> {
        NonNull::new(object).map(Self)
    }

    const fn as_ptr(&self) -> Object {
        self.0.as_ptr()
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the reference that this holds, given back once.
        unsafe { objc_release(self.as_ptr()) };
    }
}

/// An autorelease pool, since a thread of Eileen's has none. Dropping it frees what the calls
/// made in its time left in it.
struct Pool(*mut c_void);

impl Pool {
    fn new() -> Self {
        // SAFETY: popped once, on this thread, since a pointer keeps it from being sent.
        Self(unsafe { objc_autoreleasePoolPush() })
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        // SAFETY: the pool that `new` pushed, after every pool made later went.
        unsafe { objc_autoreleasePoolPop(self.0) };
    }
}

fn string(text: &str) -> Option<Owned> {
    const UTF8: usize = 4;
    let class = class(c"NSString")?;
    // SAFETY: every class has `alloc`; what it gives goes to an `init` at once, which takes over
    // its reference.
    let new = unsafe { GIVES(class, method(c"alloc")) };
    let init = method(c"initWithBytes:length:encoding:");
    // SAFETY: a new string, or nil, which answers nil. It copies the bytes, `text.len()` of them.
    Owned::new(unsafe { TAKES_BYTES(new, init, text.as_ptr(), text.len(), UTF8) })
}

/// The framework of this Mac.
pub(crate) struct LocalAuthentication;

impl Framework for LocalAuthentication {
    fn has_screen(&self) -> bool {
        has_graphics(session_flags())
    }

    fn context(&self, policy: Policy) -> Option<Box<dyn Evaluation>> {
        let context = Context::new(policy)?;
        Some(Box::new(context))
    }
}

/// One `LAContext`, which stays on the thread that made it.
struct Context {
    object: Owned,
    policy: Policy,
}

impl Context {
    /// A context that lets no earlier pass count, or `None` where macOS has no such class.
    ///
    /// In a build for tests it may not show its window, and there is none at all if the framework
    /// does not confirm that: no test may bring one up on somebody's screen.
    fn new(policy: Policy) -> Option<Self> {
        let _pool = Pool::new();
        let class = class(c"LAContext")?;
        // SAFETY: every class has `new`, which gives an object with a reference of its own.
        let object = Owned::new(unsafe { GIVES(class, method(c"new")) })?;
        let context = Self { object, policy };
        if cfg!(test) {
            let set = method(c"setInteractionNotAllowed:");
            // SAFETY: an `LAContext`, whose property is a `BOOL`.
            unsafe { TAKES_BOOL(context.object.as_ptr(), set, 1) };
        }
        let set = method(c"setTouchIDAuthenticationAllowableReuseDuration:");
        // SAFETY: an `LAContext`, whose property is an `NSTimeInterval`.
        unsafe { TAKES_SECONDS(context.object.as_ptr(), set, 0.0) };
        // The framework calls this button's press a cancel, and Eileen takes it for a no.
        context.title(c"setLocalizedCancelTitle:", "Deny")?;
        if policy == Policy::Finger {
            // Without a title, the button that offers the password is not there.
            context.title(c"setLocalizedFallbackTitle:", "")?;
        }
        (!cfg!(test) || context.is_silent()).then_some(context)
    }

    /// Gives a button of the window its title, through the property that `set` names.
    fn title(&self, set: &CStr, title: &str) -> Option<()> {
        let title = string(title)?;
        // SAFETY: an `LAContext`, whose titles are strings that it copies.
        unsafe { TAKES(self.object.as_ptr(), method(set), title.as_ptr()) };
        Some(())
    }

    fn is_silent(&self) -> bool {
        // SAFETY: an `LAContext`, whose property is a `BOOL`.
        unsafe { GIVES_BOOL(self.object.as_ptr(), method(c"interactionNotAllowed")) != 0 }
    }
}

/// The number that `LAContext.h` gives a policy.
const fn number(policy: Policy) -> isize {
    match policy {
        Policy::Finger => 1,
        Policy::Owner => 2,
    }
}

impl Evaluation for Context {
    fn can_start(&self) -> Outcome {
        let _pool = Pool::new();
        let (context, mut error) = (self.object.as_ptr(), null_mut());
        let can = method(c"canEvaluatePolicy:error:");
        // SAFETY: an `LAContext`, one of its policies and a place for an error on the pool.
        let can = unsafe { CAN_EVALUATE(context, can, number(self.policy), &raw mut error) };
        if can != 0 {
            return Ok(());
        }
        // SAFETY: an `NSError` or nil, which is what the method gives where it says no.
        Err(unsafe { fault(error) })
    }

    fn start(&self, words: &CheckWords, reply: Reply) {
        let _pool = Pool::new();
        let Some(words) = string(words.as_str()) else { return reply(Err(Fault::Other(0))) };
        let reply = Arc::new(Heard(reply));
        let block = Block::new(&reply);
        let evaluate = method(c"evaluatePolicy:localizedReason:reply:");
        let context = self.object.as_ptr();
        // SAFETY: an `LAContext`, one of its policies, words with something in them (for none it
        // throws) and a block of the type it calls. The block and `reply` live until this returns,
        // and the framework copies the block to keep it for longer.
        unsafe {
            EVALUATES(context, evaluate, number(self.policy), words.as_ptr(), &raw const block);
        };
    }

    fn end(&self) {
        let _pool = Pool::new();
        // SAFETY: an `LAContext`, on which this may be called at any time and more than once.
        unsafe { DOES(self.object.as_ptr(), method(c"invalidate")) };
    }
}

/// What a block captures: a reply that all its copies share.
struct Heard(Reply);

/// A `void (^)(BOOL success, NSError *error)` as clang lays one out that captures one pointer (its
/// "Block Implementation Specification").
#[repr(C)]
struct Block<'a> {
    class: *const c_void,
    flags: i32,
    reserved: i32,
    invoke: unsafe extern "C" fn(*const Block<'_>, u8, Object),
    descriptor: *const Descriptor,
    /// From an `Arc`. A block on the stack borrows a reference, and each copy holds one of its own.
    heard: *const Heard,
    borrowed: PhantomData<&'a Arc<Heard>>,
}

#[repr(C)]
struct Descriptor {
    reserved: usize,
    size: usize,
    copy: unsafe extern "C" fn(*const Block<'_>, *const Block<'_>),
    dispose: unsafe extern "C" fn(*const Block<'_>),
    signature: *const c_char,
}

// SAFETY: a constant that nothing writes, and the pointers in it are to constants.
unsafe impl Sync for Descriptor {}

static DESCRIPTOR: Descriptor = Descriptor {
    reserved: 0,
    size: size_of::<Block<'_>>(),
    copy: copied,
    dispose: disposed,
    signature: c"v20@?0B8@\"NSError\"12".as_ptr(),
};

impl<'a> Block<'a> {
    /// A block on the stack.
    fn new(heard: &'a Arc<Heard>) -> Self {
        Self {
            class: (&raw const _NSConcreteStackBlock).cast(),
            // `BLOCK_HAS_COPY_DISPOSE | BLOCK_HAS_SIGNATURE`.
            flags: 1 << 25 | 1 << 30,
            reserved: 0,
            invoke: called,
            descriptor: &raw const DESCRIPTOR,
            heard: Arc::as_ptr(heard),
            borrowed: PhantomData,
        }
    }
}

/// What a copy of the block does first: it takes a reference.
unsafe extern "C" fn copied(copy: *const Block<'_>, _from: *const Block<'_>) {
    // SAFETY: the runtime has filled the copy, bit by bit, before it calls this.
    let heard = unsafe { (*copy).heard };
    // SAFETY: from an `Arc` that lives, since the block that was copied has a reference.
    unsafe { Arc::increment_strong_count(heard) };
}

/// What a copy of the block does last: it gives its reference back.
unsafe extern "C" fn disposed(copy: *const Block<'_>) {
    // SAFETY: the runtime frees the copy after it called this.
    let heard = unsafe { (*copy).heard };
    // SAFETY: the reference that `copied` took for this copy, given back once.
    unsafe { Arc::decrement_strong_count(heard) };
}

/// What the framework calls. A yes comes with no error; one that came with it would be none.
unsafe extern "C" fn called(block: *const Block<'_>, success: u8, error: Object) {
    // SAFETY: a block is called with itself, which lives for the call.
    let heard = unsafe { (*block).heard };
    // SAFETY: the block has a reference, or borrows one for as long as it lives.
    let Heard(reply) = unsafe { &*heard };
    // SAFETY: the framework gives an `NSError` or nil.
    let fault = unsafe { fault(error) };
    reply(if success != 0 && error.is_null() { Ok(()) } else { Err(fault) });
}

/// What an `NSError` says. Nil says nothing, which is an error too.
///
/// # Safety
///
/// `error` is an `NSError` or nil.
unsafe fn fault(error: Object) -> Fault {
    const SYSTEM_CANCEL: i64 = -4;
    if error.is_null() {
        return Fault::Other(0);
    }
    let _pool = Pool::new();
    // SAFETY: an `NSError`, whose code is an `NSInteger`.
    let code = unsafe { GIVES_NUMBER(error, method(c"code")) };
    let code = i64::try_from(code).unwrap_or(i64::MIN);
    // SAFETY: an `NSError`, whose domain is a string.
    let domain = unsafe { GIVES(error, method(c"domain")) };
    // SAFETY: a constant that the framework sets as it loads.
    let own = unsafe { LAErrorDomain };
    // SAFETY: a string, which compares itself with another.
    let same = unsafe { COMPARES(domain, method(c"isEqualToString:"), own) };
    if same == 0 {
        return Fault::Other(code);
    }
    // SAFETY: as this function asks for it.
    let is_the_lid = code == SYSTEM_CANCEL && unsafe { blames_the_lid(error) };
    if is_the_lid { Fault::LidClosed } else { Fault::Check(code) }
}

/// Whether an error says that the lid is closed over the sensor. Every system cancel has the same
/// code, so the text decides: the whole of it, since that of another cancel can hold words of the
/// program that brought it about.
///
/// # Safety
///
/// `error` is an `NSError`.
unsafe fn blames_the_lid(error: Object) -> bool {
    const TEXT: &str = "Touch ID is not available in closed clamshell mode.";
    let (Some(key), Some(text)) = (string("NSDebugDescription"), string(TEXT)) else {
        return false;
    };
    // SAFETY: an `NSError`, whose details are a dictionary.
    let details = unsafe { GIVES(error, method(c"userInfo")) };
    // SAFETY: a dictionary, which gives an object that it holds, or nil.
    let says = unsafe { LOOKS_UP(details, method(c"objectForKey:"), key.as_ptr()) };
    // SAFETY: an object, which compares itself with another, or nil, which is equal to none.
    unsafe { COMPARES(says, method(c"isEqual:"), text.as_ptr()) != 0 }
}

/// `struct auditinfo_addr` in bsm/audit.h.
#[repr(C)]
#[derive(Default)]
struct AuditInfo {
    user: u32,
    mask: [u32; 2],
    terminal_port: i32,
    terminal_type: u32,
    terminal_address: [u32; 4],
    session: i32,
    flags: u64,
}

/// Whether a session with these flags has the screen, which one over SSH and a daemon's have not.
/// It counts as one where the kernel does not say, since the evaluation then tells.
fn has_graphics(flags: Option<u64>) -> bool {
    const AU_SESSION_FLAG_HAS_GRAPHIC_ACCESS: u64 = 0x10;
    flags.is_none_or(|flags| flags & AU_SESSION_FLAG_HAS_GRAPHIC_ACCESS != 0)
}

fn session_flags() -> Option<u64> {
    let mut info = AuditInfo::default();
    let size = i32::try_from(size_of::<AuditInfo>()).ok()?;
    // SAFETY: `info` is writable for `size` bytes, and the kernel fills no more than that.
    let failed = unsafe { getaudit_addr(&raw mut info, size) };
    (failed == 0).then_some(info.flags)
}

#[cfg(test)]
mod tests {
    use std::ffi::{CStr, c_char, c_void};
    use std::mem::{self, offset_of};
    use std::ptr::null_mut;
    use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use eileen_platform::CheckWords;
    use eileen_stdx::thread::spawn_named;

    use super::{
        AuditInfo, Block, Context, DESCRIPTOR, Descriptor, GIVES, Heard, LAErrorDomain,
        LocalAuthentication, Object, Pool, Selector, called, class, fault, has_graphics, method,
        number, objc_msgSend, session_flags, string,
    };
    use crate::person_check::{Evaluation as _, Fault, Framework as _, Outcome, Policy, Reply};

    // Block.h and objc/runtime.h.
    unsafe extern "C" {
        fn _Block_copy(block: *const c_void) -> *const c_void;
        fn _Block_release(block: *const c_void);
        fn _Block_signature(block: *const c_void) -> *const c_char;
        fn objc_setAssociatedObject(
            to: Object,
            key: *const c_void,
            block: *const c_void,
            how: usize,
        );
        fn class_getInstanceMethod(class: Object, name: Selector) -> *mut c_void;
        fn method_setImplementation(method: *mut c_void, to: *const c_void) -> *const c_void;
    }

    messages! {
        GIVES_SECONDS: fn() -> f64;
        GIVES_TEXT: fn() -> *const c_char;
        MAKES_AN_ERROR: fn(Object, isize, Object) -> Object;
        MAKES_A_DICTIONARY: fn(Object, Object) -> Object;
    }

    const POLICIES: [Policy; 2] = [Policy::Finger, Policy::Owner];
    const INVALID_CONTEXT: Outcome = Err(Fault::Check(-10));
    const NOT_INTERACTIVE: Outcome = Err(Fault::Check(-1004));
    /// Far longer than any answer took.
    const SOON: Duration = Duration::from_secs(10);

    fn words() -> CheckWords {
        CheckWords::new("answer a test in Zürich").unwrap()
    }

    /// A reply that passes on what it hears. The channel closes once every copy of it is freed.
    fn tells(told: SyncSender<Outcome>) -> Reply {
        Box::new(move |outcome| told.send(outcome).unwrap())
    }

    /// The one outcome of an evaluation, after which nothing holds its reply any more.
    fn only(heard: &Receiver<Outcome>) -> Outcome {
        let outcome = heard.recv_timeout(SOON).unwrap();
        assert_eq!(heard.recv_timeout(SOON), Err(RecvTimeoutError::Disconnected), "freed");
        outcome
    }

    /// The text of the property `name`, or `None` for nil.
    fn text(object: Object, name: &CStr) -> Option<String> {
        let _pool = Pool::new();
        // SAFETY: an object whose property is a string.
        let string = unsafe { GIVES(object, method(name)) };
        // SAFETY: a string, or nil, which gives null.
        let bytes = unsafe { GIVES_TEXT(string, method(c"UTF8String")) };
        // SAFETY: a C string that lives as long as the pool.
        (!bytes.is_null()).then(|| unsafe { CStr::from_ptr(bytes) }.to_str().unwrap().to_owned())
    }

    /// Has the object keep a copy of a block with this reply until it is freed.
    fn keeps(object: Object, reply: Reply) {
        const COPY: usize = 0o1403;
        let reply = Arc::new(Heard(reply));
        let block = Block::new(&reply);
        let key = (&raw const DESCRIPTOR).cast();
        // SAFETY: an object, and a block that the runtime copies.
        unsafe { objc_setAssociatedObject(object, key, (&raw const block).cast(), COPY) };
    }

    #[test]
    fn a_context_of_a_test_never_shows_a_window() {
        for policy in POLICIES {
            assert!(Context::new(policy).unwrap().is_silent(), "{policy:?}");
        }
    }

    #[test]
    fn the_window_says_deny_and_offers_no_password_beside_the_finger() {
        for (policy, raw, fallback) in [(Policy::Finger, 1, Some("")), (Policy::Owner, 2, None)] {
            assert_eq!(number(policy), raw, "{policy:?}: as `LAContext.h` has it");
            let context = Context::new(policy).unwrap();
            let object = context.object.as_ptr();
            assert_eq!(text(object, c"localizedCancelTitle").as_deref(), Some("Deny"));
            let title = text(object, c"localizedFallbackTitle");
            assert_eq!(title.as_deref(), fallback, "{policy:?}: nil is the system's own button");
            let reuse = method(c"touchIDAuthenticationAllowableReuseDuration");
            // SAFETY: an `LAContext`, whose property is an `NSTimeInterval`.
            let reuse = unsafe { GIVES_SECONDS(object, reuse) };
            assert!(reuse.abs() < f64::EPSILON, "no earlier finger counts for {reuse} s");
        }
    }

    #[test]
    fn the_block_is_one_the_system_can_copy_describe_call_and_free() {
        assert_eq!((size_of::<Block<'_>>(), offset_of!(Block<'_>, invoke)), (40, 16), "the block");
        assert_eq!((size_of::<Descriptor>(), DESCRIPTOR.size), (40, 40), "its descriptor");
        let (told, heard) = sync_channel(1);
        let reply = Arc::new(Heard(tells(told)));
        let block = Block::new(&reply);
        let on_the_stack: *const c_void = (&raw const block).cast();
        // SAFETY: a block, which lives until the end of its borrow.
        let signature = unsafe { _Block_signature(on_the_stack) };
        // SAFETY: the block's own C string, which lives for ever.
        assert_eq!(unsafe { CStr::from_ptr(signature) }, c"v20@?0B8@\"NSError\"12", "its type");
        // SAFETY: as above.
        let copy = unsafe { _Block_copy(on_the_stack) };
        assert_ne!(copy, on_the_stack, "a copy of its own");
        assert_eq!(Arc::strong_count(&reply), 2, "with a reference of its own");
        // SAFETY: a copy on the heap, which only counts one more.
        assert_eq!(unsafe { _Block_copy(copy) }, copy, "the same copy");
        // SAFETY: one of the two that were counted.
        unsafe { _Block_release(copy) };
        assert_eq!(Arc::strong_count(&reply), 2, "it lives");
        drop(reply);
        let its: *const Block<'_> = copy.cast();
        // SAFETY: a block, which the other count keeps.
        let invoke = unsafe { (*its).invoke };
        // SAFETY: a block is called with itself; nil is an error it knows.
        unsafe { invoke(its, 0, null_mut()) };
        // SAFETY: the last of the two.
        unsafe { _Block_release(copy) };
        assert_eq!(only(&heard), Err(Fault::Other(0)), "it outlived the block it is a copy of");
    }

    /// An `NSError` of the domain that says this to a programmer, on the pool.
    fn error(domain: Object, code: isize, says: &str) -> Object {
        let (key, says) = (string("NSDebugDescription").unwrap(), string(says).unwrap());
        let (dictionary, make) = (class(c"NSDictionary"), method(c"dictionaryWithObject:forKey:"));
        // SAFETY: `NSDictionary` has this method, and holds what it is given.
        let details =
            unsafe { MAKES_A_DICTIONARY(dictionary.unwrap(), make, says.as_ptr(), key.as_ptr()) };
        let make = method(c"errorWithDomain:code:userInfo:");
        // SAFETY: `NSError` has this method.
        unsafe { MAKES_AN_ERROR(class(c"NSError").unwrap(), make, domain, code, details) }
    }

    #[test]
    fn only_a_pass_without_an_error_is_a_yes() {
        let _pool = Pool::new();
        // SAFETY: a constant that the framework sets as it loads.
        let own = unsafe { LAErrorDomain };
        let other = string("NSCocoaErrorDomain").unwrap();
        let (cancel, lost) = (error(own, -2, "no"), error(other.as_ptr(), 4097, "gone"));
        for (success, error, expected) in [
            (1, null_mut(), Ok(())),
            (0, null_mut(), Err(Fault::Other(0))),
            (1, cancel, Err(Fault::Check(-2))),
            (0, cancel, Err(Fault::Check(-2))),
            (0, lost, Err(Fault::Other(4097))),
        ] {
            let (told, heard) = sync_channel(1);
            let reply = Arc::new(Heard(tells(told)));
            let block = Block::new(&reply);
            // SAFETY: a block is called with itself, and with an error or nil.
            unsafe { called(&raw const block, success, error) };
            assert_eq!(heard.try_recv(), Ok(expected), "success {success}");
        }
    }

    #[test]
    fn a_closed_lid_is_known_by_the_whole_of_its_text() {
        let _pool = Pool::new();
        // SAFETY: a constant that the framework sets as it loads.
        let own = unsafe { LAErrorDomain };
        let other = string("NSCocoaErrorDomain").unwrap();
        let text = "Touch ID is not available in closed clamshell mode.";
        let quoted = format!("Canceled by another authentication: {text}");
        for (domain, code, says, expected) in [
            (own, -4, text, Fault::LidClosed),
            (own, -4, quoted.as_str(), Fault::Check(-4)),
            (own, -6, text, Fault::Check(-6)),
            (other.as_ptr(), -4, text, Fault::Other(-4)),
        ] {
            // SAFETY: an `NSError`.
            let fault = unsafe { fault(error(domain, code, says)) };
            assert_eq!(fault, expected, "{code}: {says}");
        }
        let details = method(c"errorWithDomain:code:userInfo:");
        // SAFETY: `NSError` has this method, and takes nil for no more to say.
        let bare =
            unsafe { MAKES_AN_ERROR(class(c"NSError").unwrap(), details, own, -4, null_mut()) };
        // SAFETY: an `NSError`.
        assert_eq!(unsafe { fault(bare) }, Fault::Check(-4), "without a text");
    }

    /// What the two functions below were asked: the policy's number, and the words if any came.
    static ASKED: Mutex<Vec<(isize, Option<String>)>> = Mutex::new(Vec::new());

    /// Stands in for `canEvaluatePolicy:error:`, and says yes.
    unsafe extern "C" fn can(_: Object, _: Selector, policy: isize, _: *mut Object) -> u8 {
        ASKED.lock().unwrap().push((policy, None));
        1
    }

    /// Stands in for `evaluatePolicy:localizedReason:reply:`, and lets the person pass.
    unsafe extern "C" fn passes(
        _: Object,
        _: Selector,
        policy: isize,
        words: Object,
        reply: *const Block<'_>,
    ) {
        ASKED.lock().unwrap().push((policy, text(words, c"description")));
        // SAFETY: a block, which lives for this call.
        let invoke = unsafe { (*reply).invoke };
        // SAFETY: a block is called with itself; nil is no error.
        unsafe { invoke(reply, 1, null_mut()) };
    }

    /// No test can pass the real check, so two methods of `LAContext` are replaced here, in the
    /// process that this test has for itself.
    #[test]
    fn a_question_reaches_the_framework_by_its_policy_and_in_its_words() {
        for (name, function) in [
            (c"canEvaluatePolicy:error:", can as *const c_void),
            (c"evaluatePolicy:localizedReason:reply:", passes as *const c_void),
        ] {
            // SAFETY: a class and the name of a method.
            let method =
                unsafe { class_getInstanceMethod(class(c"LAContext").unwrap(), method(name)) };
            assert!(!method.is_null(), "{name:?}");
            // SAFETY: a method, and a function of its type.
            unsafe { method_setImplementation(method, function) };
        }
        for policy in POLICIES {
            let context = LocalAuthentication.context(policy).unwrap();
            assert_eq!(context.can_start(), Ok(()), "{policy:?}: a look");
            let (told, heard) = sync_channel(1);
            context.start(&words(), tells(told));
            assert_eq!(only(&heard), Ok(()), "{policy:?}: the person passed");
        }
        let words = Some(words().as_str().to_owned());
        let asked = [(1, None), (1, words.clone()), (2, None), (2, words)];
        assert_eq!(*ASKED.lock().unwrap(), asked, "each by its own policy, and in the same words");
    }

    /// On a thread of its own, which has no run loop, as whoever asks has none.
    #[test]
    fn an_evaluation_fails_as_the_look_before_it_said_or_for_want_of_its_window() {
        let asking = spawn_named("asks", || {
            for policy in POLICIES {
                let (told, heard) = sync_channel(1);
                let context = Context::new(policy).unwrap();
                let expected = context.can_start().and(NOT_INTERACTIVE);
                context.start(&words(), tells(told));
                assert_eq!(only(&heard), expected, "{policy:?}");
            }
        });
        asking.unwrap().join().unwrap();
    }

    #[test]
    fn an_evaluation_that_was_ended_answers_once_and_with_no_yes() {
        let context = Context::new(Policy::Owner).unwrap();
        let (told, heard) = sync_channel(1);
        context.start(&words(), tells(told));
        context.end();
        assert!(only(&heard).is_err(), "nobody was asked");
        context.end();
        assert_eq!(context.can_start(), INVALID_CONTEXT, "it is of no more use");
        let (told, heard) = sync_channel(1);
        context.start(&words(), tells(told));
        assert_eq!(only(&heard), INVALID_CONTEXT, "nor when it is asked");
    }

    #[test]
    fn a_hundred_questions_in_a_row_leave_nothing_behind() {
        let (told, heard) = sync_channel(1);
        let (kept, gone) = sync_channel(1);
        for _ in 0..100 {
            let context = Context::new(Policy::Owner).unwrap();
            keeps(context.object.as_ptr(), tells(kept.clone()));
            context.start(&words(), tells(told.clone()));
            assert!(heard.recv_timeout(SOON).unwrap().is_err(), "nobody was asked");
            context.end();
        }
        drop((told, kept));
        assert_eq!(heard.recv_timeout(SOON), Err(RecvTimeoutError::Disconnected), "no reply");
        assert_eq!(gone.recv_timeout(SOON), Err(RecvTimeoutError::Disconnected), "no context");
    }

    #[test]
    fn a_session_over_the_network_has_no_screen() {
        assert_eq!((size_of::<AuditInfo>(), offset_of!(AuditInfo, flags)), (48, 40), "the layout");
        assert!(session_flags().is_some(), "every process may read its own");
        // `HAS_AUTHENTICATED`, `HAS_CONSOLE_ACCESS`, `HAS_TTY` and `HAS_GRAPHIC_ACCESS`, as read
        // in a window on the desktop.
        assert!(has_graphics(Some(0x6030)), "a desktop");
        assert!(!has_graphics(Some(0x5020)), "`IS_REMOTE` with a terminal");
        assert!(has_graphics(None), "not known");
    }
}
