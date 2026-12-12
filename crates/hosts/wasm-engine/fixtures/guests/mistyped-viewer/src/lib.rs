//! Nonconforming fixture guest: viewer-shaped world whose render-env record
//! has `project: string` instead of `project: option<string>`.

wit_bindgen::generate!({
    world: "viewer",
    inline: r#"
package lattice:app@1.0.0;

interface types {
    record render-env {
        instance: string,
        project: string,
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
}
"#,
});

struct Component;

impl Guest for Component {
    fn load(_state: Vec<u8>) -> Result<(), String> {
        Ok(())
    }

    fn render(env: RenderEnv) -> Vec<u8> {
        env.instance.into_bytes()
    }

    fn handle(_event: Vec<u8>) -> Result<Vec<Action>, String> {
        Ok(Vec::new())
    }
}

export!(Component);
