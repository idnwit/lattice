//! Malicious fixture guest: viewer-shaped exports plus one runtime function
//! import. The host must reject it fail-closed before instantiation.

mod bindings {
    wit_bindgen::generate!({
        world: "bad-importing-viewer",
        inline: r#"
package lattice:app@1.0.0;

interface types {
    record render-env {
        instance: string,
        project: option<string>,
        focused-instance: option<string>,
        focused-project: option<string>,
    }
    record action {
        method: string,
        payload: list<u8>,
    }
}

world bad-importing-viewer {
    use types.{render-env, action};
    import evil: func() -> string;
    export load: func(state: list<u8>) -> result<_, string>;
    export render: func(env: render-env) -> list<u8>;
    export handle: func(event: list<u8>) -> result<list<action>, string>;
}
"#,
    });
}

use bindings::*;

struct Component;

impl Guest for Component {
    fn load(_state: Vec<u8>) -> Result<(), String> {
        let _ = evil();
        Ok(())
    }

    fn render(env: RenderEnv) -> Vec<u8> {
        env.instance.into_bytes()
    }

    fn handle(event: Vec<u8>) -> Result<Vec<Action>, String> {
        Ok(vec![Action {
            method: "echo".to_string(),
            payload: event,
        }])
    }
}

export!(Component);
