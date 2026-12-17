use helix_event::register_hook;
use helix_view::events::DocumentFocusLost;
use helix_view::handlers::Handlers;

use crate::job::{self};
use crate::ui;

pub(super) fn register_hooks(_handlers: &Handlers) {
    register_hook!(move |_event: &mut DocumentFocusLost<'_>| {
        let already_open = ui::Prompt::already_open();
        job::dispatch_blocking(move |_, compositor| {
            compositor.remove_type_if(already_open);
        });
        Ok(())
    });
}

#[cfg(test)]
mod tests {
    use crate::{compositor::Compositor, ui::Prompt};

    #[test]
    fn delayed_cleanup_removes_only_prompts_from_before_focus_loss() {
        let prompt = || Prompt::new(":".into(), None, |_, _| vec![], |_, _, _| {});
        let mut layers = Compositor::new(Default::default());
        layers.push(Box::new(prompt()));
        let old = Prompt::already_open();
        layers.push(Box::new(prompt()));
        layers.remove_type_if(&old);
        assert_eq!(layers.layer_count(), 1);
        assert!(!old(layers.find::<Prompt>().unwrap()));
    }
}
