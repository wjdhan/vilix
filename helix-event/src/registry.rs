//! A global registry where events are registered and can be
//! subscribed to by registering hooks. The registry identifies event
//! types using their type name so multiple event with the same type name
//! may not be registered (will cause a panic to ensure soundness)

use std::any::TypeId;

use anyhow::{bail, Result};
use hashbrown::hash_map::Entry;
use hashbrown::HashMap;
use parking_lot::RwLock;

use crate::hook::ErasedHook;
use crate::runtime_local;

/// Who registered a hook: what [`own_hooks`](crate::own_hooks) gave before
/// the hook was registered. [`remove_hooks`](crate::remove_hooks) takes the
/// hooks of one owner out again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HookOwner(u64);

pub struct Registry {
    events: HashMap<&'static str, TypeId, foldhash::fast::FixedState>,
    handlers: HashMap<&'static str, Vec<(HookOwner, ErasedHook)>, foldhash::fast::FixedState>,
    /// The owner of the hooks that are registered now.
    owner: HookOwner,
    /// How many owners there were.
    owners: u64,
}

impl Registry {
    pub const fn new() -> Registry {
        Registry {
            // hardcoded random number is good enough here we don't care about DOS resistance
            // and avoids the additional complexity of `Option<Registry>`
            events: HashMap::with_hasher(foldhash::fast::FixedState::with_seed(72536814787)),
            handlers: HashMap::with_hasher(foldhash::fast::FixedState::with_seed(72536814787)),
            owner: HookOwner(0),
            owners: 0,
        }
    }

    /// A new owner: the hooks registered from now on are its, until the
    /// next owner begins.
    pub fn own_hooks(&mut self) -> HookOwner {
        self.owners += 1;
        self.owner = HookOwner(self.owners);
        self.owner
    }

    /// Takes the hooks of `owner` out and drops them. The events stay
    /// registered, and so do the hooks of every other owner.
    pub fn remove_hooks(&mut self, owner: HookOwner) {
        for hooks in self.handlers.values_mut() {
            hooks.retain(|(of, _)| *of != owner);
        }
    }

    /// How many hooks are registered, of all events.
    pub fn hook_count(&self) -> usize {
        self.handlers.values().map(Vec::len).sum()
    }

    pub fn register_event<E: Event + 'static>(&mut self) {
        let ty = TypeId::of::<E>();
        assert_eq!(ty, TypeId::of::<E::Static>());
        match self.events.entry(E::ID) {
            Entry::Occupied(entry) => {
                if entry.get() == &ty {
                    // don't warn during tests to avoid log spam
                    #[cfg(not(feature = "integration_test"))]
                    panic!("Event {} was registered multiple times", E::ID);
                } else {
                    panic!("Multiple events with ID {} were registered", E::ID);
                }
            }
            Entry::Vacant(ent) => {
                ent.insert(ty);
                self.handlers.insert(E::ID, Vec::new());
            }
        }
    }

    /// # Safety
    ///
    /// `hook` must be totally generic over all lifetime parameters of `E`. For
    /// example if `E` was a known type `Foo<'a, 'b> then the correct trait bound
    /// would be `F: for<'a, 'b, 'c> Fn(&'a mut Foo<'b, 'c>)` but there is no way to
    /// express that kind of constraint for a generic type with the rust type system
    /// right now.
    pub unsafe fn register_hook<E: Event>(
        &mut self,
        hook: impl Fn(&mut E) -> Result<()> + 'static + Send + Sync,
    ) {
        // ensure event type ids match so we can rely on them always matching
        let id = E::ID;
        let Some(&event_id) = self.events.get(id) else {
            panic!("Tried to register handler for unknown event {id}");
        };
        assert!(
            TypeId::of::<E::Static>() == event_id,
            "Tried to register invalid hook for event {id}"
        );
        let hook = ErasedHook::new(hook);
        self.handlers.get_mut(id).unwrap().push((self.owner, hook));
    }

    pub fn register_dynamic_hook(
        &mut self,
        hook: impl Fn() -> Result<()> + 'static + Send + Sync,
        id: &str,
    ) -> Result<()> {
        // ensure event type ids match so we can rely on them always matching
        if self.events.get(id).is_none() {
            bail!("Tried to register handler for unknown event {id}");
        };
        let hook = ErasedHook::new_dynamic(hook);
        self.handlers.get_mut(id).unwrap().push((self.owner, hook));
        Ok(())
    }

    pub fn dispatch<E: Event>(&self, mut event: E) {
        let Some(hooks) = self.handlers.get(E::ID) else {
            log::error!("Dispatched unknown event {}", E::ID);
            return;
        };
        let event_id = self.events[E::ID];

        assert_eq!(
            TypeId::of::<E::Static>(),
            event_id,
            "Tried to dispatch invalid event {}",
            E::ID
        );

        for (_, hook) in hooks {
            // safety: event type is the same
            if let Err(err) = unsafe { hook.call(&mut event) } {
                log::error!("{} hook failed: {err:#?}", E::ID);
                crate::status::report_blocking(err);
            }
        }
    }
}

runtime_local! {
    static REGISTRY: RwLock<Registry> = RwLock::new(Registry::new());
}

pub(crate) fn with<T>(f: impl FnOnce(&Registry) -> T) -> T {
    f(&REGISTRY.read())
}

pub(crate) fn with_mut<T>(f: impl FnOnce(&mut Registry) -> T) -> T {
    f(&mut REGISTRY.write())
}

/// # Safety
/// The number of specified lifetimes and the static type *must* be correct.
/// This is ensured automatically by the [`events`](crate::events)
/// macro.
pub unsafe trait Event: Sized {
    /// Globally unique (case sensitive)  string that identifies this type.
    /// A good candidate is the events type name
    const ID: &'static str;
    const LIFETIMES: usize;
    type Static: Event + 'static;
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::Registry;
    use crate::events;

    events! {
        Typed { by: usize }
    }

    /// A hook that adds what is typed to `sum` and lives as long as `alive`
    /// has a second owner.
    fn adding(
        sum: &Arc<AtomicUsize>,
        alive: &Arc<()>,
    ) -> impl Fn(&mut Typed) -> anyhow::Result<()> + Send + Sync + 'static {
        let (sum, alive) = (Arc::clone(sum), Arc::clone(alive));
        move |event: &mut Typed| {
            let _ = &alive;
            sum.fetch_add(event.by, Ordering::Relaxed);
            Ok(())
        }
    }

    /// The hooks of an owner are taken out and dropped when it says so; the
    /// event and the hooks of the other owners stay.
    #[test]
    fn the_hooks_of_an_owner_are_taken_out_and_the_others_stay() {
        let mut registry = Registry::new();
        registry.register_event::<Typed>();
        let (first_sum, second_sum) = (Arc::default(), Arc::default());
        let (first_alive, second_alive) = (Arc::new(()), Arc::new(()));

        let first = registry.own_hooks();
        // safety: `Typed` has no lifetime
        unsafe { registry.register_hook(adding(&first_sum, &first_alive)) };
        unsafe { registry.register_hook(adding(&first_sum, &first_alive)) };
        let second = registry.own_hooks();
        assert_ne!(first, second);
        unsafe { registry.register_hook(adding(&second_sum, &second_alive)) };
        assert_eq!(registry.hook_count(), 3);

        registry.dispatch(Typed { by: 1 });
        assert_eq!(first_sum.load(Ordering::Relaxed), 2);
        assert_eq!(second_sum.load(Ordering::Relaxed), 1);

        registry.remove_hooks(first);
        assert_eq!(registry.hook_count(), 1);
        // what the hooks held is dropped with them
        assert_eq!(Arc::strong_count(&first_alive), 1);
        assert_eq!(Arc::strong_count(&second_alive), 2);
        registry.dispatch(Typed { by: 10 });
        assert_eq!(first_sum.load(Ordering::Relaxed), 2);
        assert_eq!(second_sum.load(Ordering::Relaxed), 11);

        // an owner that has no hook any more
        registry.remove_hooks(first);
        assert_eq!(registry.hook_count(), 1);
        // a dynamic hook is its owner's too
        let third = registry.own_hooks();
        let sum = Arc::clone(&first_sum);
        let hook = move || {
            sum.fetch_add(100, Ordering::Relaxed);
            Ok(())
        };
        registry.register_dynamic_hook(hook, "Typed").unwrap();
        registry.dispatch(Typed { by: 0 });
        assert_eq!(first_sum.load(Ordering::Relaxed), 102);
        registry.remove_hooks(third);
        registry.remove_hooks(second);
        assert_eq!(registry.hook_count(), 0);
        assert_eq!(Arc::strong_count(&second_alive), 1);
        registry.dispatch(Typed { by: 1000 });
        assert_eq!(first_sum.load(Ordering::Relaxed), 102);
        assert_eq!(second_sum.load(Ordering::Relaxed), 11);
    }
}
