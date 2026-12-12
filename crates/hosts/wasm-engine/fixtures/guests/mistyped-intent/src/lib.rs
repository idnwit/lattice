//! Nonconforming fixture guest: runner-shaped world whose intent parameters
//! are reversed, so exact parameter names and order do not match v1.

wit_bindgen::generate!({
    world: "runner",
    inline: r#"
package lattice:app@1.0.0;

world runner {
    export init: func(params: list<u8>) -> result<_, string>;
    export load: func(state: list<u8>) -> result<_, string>;
    export intent: func(payload: list<u8>, method: string) -> result<_, string>;
    export state: func() -> list<u8>;
}
"#,
});

struct Component;

impl Guest for Component {
    fn init(_params: Vec<u8>) -> Result<(), String> {
        Ok(())
    }

    fn load(_state: Vec<u8>) -> Result<(), String> {
        Ok(())
    }

    fn intent(_payload: Vec<u8>, _method: String) -> Result<(), String> {
        Ok(())
    }

    fn state() -> Vec<u8> {
        b"runner-state".to_vec()
    }
}

export!(Component);
