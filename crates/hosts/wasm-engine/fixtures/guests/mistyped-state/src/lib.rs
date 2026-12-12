//! Nonconforming fixture guest: runner-shaped world whose `state` export has
//! the wrong type (`string` instead of `list<u8>`). The host must reject it.

wit_bindgen::generate!({
    world: "runner",
    inline: r#"
package lattice:app@1.0.0;

world runner {
    export init: func(params: list<u8>) -> result<_, string>;
    export load: func(state: list<u8>) -> result<_, string>;
    export intent: func(method: string, payload: list<u8>) -> result<_, string>;
    export state: func() -> string;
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

    fn intent(_method: String, _payload: Vec<u8>) -> Result<(), String> {
        Ok(())
    }

    fn state() -> String {
        "runner-state".to_string()
    }
}

export!(Component);
