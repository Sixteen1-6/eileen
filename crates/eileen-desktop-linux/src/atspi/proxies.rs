//! The D-Bus interfaces the client calls, as zbus proxies, with the members it uses and no
//! others: the session bus's `org.a11y.Bus` and `org.a11y.Status`, which at-spi-bus-launcher
//! serves at `/org/a11y/bus`, and each accessible object's `org.a11y.atspi.Accessible`, `Action`,
//! `Application`, `Text` and `Value` (at-spi2-core 2.52's introspection). No property has a setter,
//! so neither `IsEnabled` nor a slider can be written through them, and no action can be done.
//!
//! Every proxy is built with `CacheProperties::No`, so building one makes no call and none
//! subscribes to a property's changes or its service's owner (test
//! `no_proxy_fills_a_property_cache`); an object's proxy names the app's unique name, never a
//! well-known one.

use zbus::OwnedObjectPath;
use zbus::proxy::{CacheProperties, Defaults};

use super::ObjectRef;

/// A reference to an object as AT-SPI2 sends one, `(so)`: the bus name of the app's connection
/// and the object's path.
pub(super) type Reference = (String, OwnedObjectPath);

/// The launcher's `org.a11y.Bus`.
#[zbus::proxy(
    interface = "org.a11y.Bus",
    default_service = "org.a11y.Bus",
    default_path = "/org/a11y/bus"
)]
pub(super) trait Bus {
    /// The accessibility bus's address.
    fn get_address(&self) -> zbus::Result<String>;
}

/// The launcher's `org.a11y.Status`.
#[zbus::proxy(
    interface = "org.a11y.Status",
    default_service = "org.a11y.Bus",
    default_path = "/org/a11y/bus"
)]
pub(super) trait Status {
    /// Whether toolkits are asked to put their trees on the accessibility bus.
    #[zbus(property)]
    fn is_enabled(&self) -> zbus::Result<bool>;
}

/// An object's `org.a11y.atspi.Accessible`.
#[zbus::proxy(interface = "org.a11y.atspi.Accessible")]
pub(super) trait Accessible {
    /// Its name.
    #[zbus(property)]
    fn name(&self) -> zbus::Result<String>;
    /// What its app says of it beside its name: in GTK 4 its descriptions and its tooltips.
    #[zbus(property)]
    fn description(&self) -> zbus::Result<String>;
    /// How many children it says it has.
    #[zbus(property)]
    fn child_count(&self) -> zbus::Result<i32>;
    /// What it is in.
    #[zbus(property)]
    fn parent(&self) -> zbus::Result<Reference>;
    /// The id its app gives it for automation, empty when it has none.
    #[zbus(property)]
    fn accessible_id(&self) -> zbus::Result<String>;
    /// Its role's number.
    fn get_role(&self) -> zbus::Result<u32>;
    /// Its states, in two words.
    fn get_state(&self) -> zbus::Result<Vec<u32>>;
    /// The names of the interfaces it implements.
    fn get_interfaces(&self) -> zbus::Result<Vec<String>>;
    /// All its children.
    fn get_children(&self) -> zbus::Result<Vec<Reference>>;
    /// What it has to do with other objects: the kind of each relation, and the objects.
    fn get_relation_set(&self) -> zbus::Result<Vec<(u32, Vec<Reference>)>>;
    /// Its child at `index`.
    fn get_child_at_index(&self, index: i32) -> zbus::Result<Reference>;
}

/// An object's `org.a11y.atspi.Action`. Not `GetActions`: GTK 4 answers it with translated names,
/// without the actions that are off, so its places are not those of the other calls.
#[zbus::proxy(interface = "org.a11y.atspi.Action")]
pub(super) trait Action {
    /// How many actions it has.
    #[zbus(property, name = "NActions")]
    fn n_actions(&self) -> zbus::Result<i32>;
    /// The name of its action at `index`, which no toolkit translates.
    fn get_name(&self, index: i32) -> zbus::Result<String>;
}

/// `org.a11y.atspi.Application`, which an app's root has.
#[zbus::proxy(interface = "org.a11y.atspi.Application")]
pub(super) trait Application {
    /// The toolkit that the app's objects are of.
    #[zbus(property)]
    fn toolkit_name(&self) -> zbus::Result<String>;
}

/// An object's `org.a11y.atspi.Value`.
#[zbus::proxy(interface = "org.a11y.atspi.Value")]
pub(super) trait Value {
    /// Where it stands.
    #[zbus(property)]
    fn current_value(&self) -> zbus::Result<f64>;
}

/// An object's `org.a11y.atspi.Text`.
#[zbus::proxy(interface = "org.a11y.atspi.Text")]
pub(super) trait Text {
    /// How many characters it holds.
    #[zbus(property)]
    fn character_count(&self) -> zbus::Result<i32>;
    /// The text from `start_offset` to `end_offset`, in characters.
    fn get_text(&self, start_offset: i32, end_offset: i32) -> zbus::Result<String>;
    /// The character at `offset`, as its code point.
    fn get_character_at_offset(&self, offset: i32) -> zbus::Result<i32>;
    /// The piece of the text at `offset` that `granularity` names, and where it starts and ends.
    /// GTK gives it as it displays it, a hidden field's mask in place of its characters.
    fn get_string_at_offset(
        &self,
        offset: i32,
        granularity: u32,
    ) -> zbus::Result<(String, i32, i32)>;
    /// How many ranges of the text are selected.
    fn get_n_selections(&self) -> zbus::Result<i32>;
    /// Where selected range `selection_num` starts, and the character after its last.
    fn get_selection(&self, selection_num: i32) -> zbus::Result<(i32, i32)>;
}

/// The proxy `P` of `object`, at its app's unique name and its path.
pub(super) async fn of<'a, P>(conn: &zbus::Connection, object: &'a ObjectRef) -> zbus::Result<P>
where
    P: Defaults + From<zbus::Proxy<'a>>,
{
    zbus::proxy::Builder::<P>::new(conn)
        .destination(&object.bus)
        .path(&object.path)
        .cache_properties(CacheProperties::No)
        .build()
        .await
}
