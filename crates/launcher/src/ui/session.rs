//! Policy belongs to GNOME. Listen only for a visible opening, retain
//! selection by identity across changes and check again at dispatch.
use super::*;
use crate::menu::Item;
use std::ffi::OsStr;

const SHELL: &str = "org.gnome.Shell";
const PATH: &str = "/io/github/lumen/Windows";
const INTERFACE: &str = "io.github.lumen.Windows";

#[derive(Default)]
pub(super) struct Session {
    pub(super) opening: Cell<Option<i64>>,
    // None is a standalone launcher. An empty list means no permission.
    policy: RefCell<Option<Vec<String>>>,
    watch: RefCell<Option<gio::SignalSubscription>>,
    lookup: RefCell<Option<gio::Cancellable>>,
}

impl Session {
    pub(super) fn allowed(&self, power: Power) -> bool {
        match self.policy.borrow().as_ref() {
            None => power.standalone().is_some(),
            Some(actions) => actions.iter().any(|id| id == power.id()),
        }
    }

    pub(super) fn allows(&self, item: &Item) -> bool {
        match item.target {
            Target::Action(Action::Power(power)) => self.allowed(power),
            _ => true,
        }
    }
}

impl Launcher {
    pub(super) fn watch_session(self: &Rc<Self>) {
        self.session.watch.take();
        if let Some(cancel) = self.session.lookup.take() {
            cancel.cancel();
        }
        if !self.window.is_visible() {
            self.session.opening.set(None);
            return;
        }
        let Some(bus) = self.window.application().and_then(|a| a.dbus_connection()) else {
            return;
        };
        self.session.policy.replace(Some(Vec::new()));
        let weak = Rc::downgrade(self);
        let subscription = bus.subscribe_to_signal(
            Some(SHELL),
            Some(INTERFACE),
            Some("SessionActionsChanged"),
            Some(PATH),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                if let Some(this) = weak.upgrade()
                    && let Some((ids,)) = signal.parameters.get::<(Vec<String>,)>()
                {
                    this.policy_changed(Some(ids));
                }
            },
        );
        self.session.watch.replace(Some(subscription));
        let weak = Rc::downgrade(self);
        let cancel = gio::Cancellable::new();
        self.session.lookup.replace(Some(cancel.clone()));
        let token = cancel.clone();
        bus.call(
            Some(SHELL),
            PATH,
            INTERFACE,
            "SessionActions",
            None,
            Some(&<(Vec<String>,)>::static_variant_type()),
            gio::DBusCallFlags::NO_AUTO_START,
            1000,
            Some(&cancel),
            move |reply| {
                if token.is_cancelled() {
                    return;
                }
                let Some(this) = weak.upgrade() else { return };
                this.session.lookup.take();
                match reply {
                    Ok(value) => {
                        if let Some((ids,)) = value.get::<(Vec<String>,)>() {
                            this.policy_changed(Some(ids));
                        }
                    }
                    Err(error)
                        if [
                            gio::DBusError::ServiceUnknown,
                            gio::DBusError::NameHasNoOwner,
                            gio::DBusError::UnknownMethod,
                            gio::DBusError::UnknownObject,
                            gio::DBusError::UnknownInterface,
                        ]
                        .into_iter()
                        .any(|kind| error.matches(kind)) =>
                    {
                        this.policy_changed(None)
                    }
                    Err(_) => (), // A timeout or denial must never bypass Shell policy.
                }
            },
        );
    }

    fn policy_changed(self: &Rc<Self>, policy: Option<Vec<String>>) {
        if *self.session.policy.borrow() == policy || !self.window.is_visible() {
            return;
        }
        self.session.policy.replace(policy);
        if self.reviewing.get() {
            let Some(item) = self
                .selection
                .item(1)
                .and_downcast::<glib::BoxedAnyObject>()
            else {
                return;
            };
            if let Row::Action(Action::Power(power)) = *item.borrow::<Row>()
                && !self.session.allowed(power)
            {
                self.escape();
                self.error("This session action is no longer available.");
            }
            return;
        }
        let text = self.entry.text();
        let query = text.trim();
        if self.view.get() != View::Menu(Page::System)
            && !(self.view.get() == View::Menu(Page::Home)
                && !query.is_empty()
                && start::matches(Page::Home, query)
                    .iter()
                    .any(|item| matches!(item.target, Target::Action(Action::Power(_)))))
        {
            return;
        }
        let selected = self
            .selection
            .selected_item()
            .and_downcast::<glib::BoxedAnyObject>();
        let removed = selected.as_ref().is_some_and(|item| {
            matches!(&*item.borrow::<Row>(), Row::Menu(entry) if !self.session.allows(entry))
        });
        self.search(selected.as_ref());
        if removed {
            self.error("This session action is no longer available.");
        }
    }

    pub(super) fn request_power(self: &Rc<Self>, power: Power) {
        if !self.session.allowed(power) {
            self.error("This session action is unavailable.");
            return;
        }
        let standalone = self.session.policy.borrow().is_none();
        let bus = self.window.application().and_then(|a| a.dbus_connection());
        self.run_task(
            async move {
                let rejected = "GNOME could not complete the session request.";
                if standalone {
                    let args: Vec<_> = power
                        .standalone()
                        .ok_or(rejected)?
                        .iter()
                        .map(OsStr::new)
                        .collect();
                    let child = gio::Subprocess::newv(&args, gio::SubprocessFlags::NONE)
                        .map_err(|_| "Could not start the GNOME session helper.")?;
                    return child.wait_check_future().await.map_err(|_| rejected);
                }
                let reply = bus
                    .ok_or(rejected)?
                    .call_future(
                        Some(SHELL),
                        PATH,
                        INTERFACE,
                        "RequestSessionAction",
                        Some(&(power.id(),).to_variant()),
                        Some(&<(bool,)>::static_variant_type()),
                        gio::DBusCallFlags::NO_AUTO_START,
                        -1,
                    )
                    .await
                    .map_err(|_| "Could not reach GNOME Shell.")?;
                match reply.get::<(bool,)>() {
                    Some((true,)) => Ok(()),
                    _ => Err(rejected),
                }
            },
            |this, ()| this.dismiss(),
        );
    }
}
