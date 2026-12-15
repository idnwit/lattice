//! Fixture guest of a later minor version: `lattice:app@1.1.0` viewer world
//! with one additive unknown export. The v1 host must ignore `extra` and run
//! the exact v1 export set.
//!
//! TODO(R9 wasm-runtime): this fixture predates the new 1.1.0 WIT contract;
//! replace its world with the required 1.1.0 host imports and exports, keep
//! `extra`, and regenerate `bin/additive-viewer.component.wasm`.

wit_bindgen::generate!({
    world: "viewer",
    inline: r#"
package lattice:app@1.1.0;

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

world viewer {
    use types.{render-env, action};
    export load: func(state: list<u8>) -> result<_, string>;
    export render: func(env: render-env) -> list<u8>;
    export handle: func(event: list<u8>) -> result<list<action>, string>;
    export extra: func() -> string;
}
"#,
});

struct Component;

impl Guest for Component {
    fn load(_state: Vec<u8>) -> Result<(), String> {
        Ok(())
    }

    fn render(env: RenderEnv) -> Vec<u8> {
        let mut out = b"tree:".to_vec();
        out.extend_from_slice(env.instance.as_bytes());
        out
    }

    fn handle(event: Vec<u8>) -> Result<Vec<Action>, String> {
        Ok(vec![Action {
            method: "echo".to_string(),
            payload: event,
        }])
    }

    fn extra() -> String {
        "additive".to_string()
    }
}

export!(Component);
