//! Nonconforming fixture guest: runner-shaped world without the required
//! `state` export. The host must reject it for a missing required export.

wit_bindgen::generate!({
    world: "runner",
    inline: r#"
package lattice:app@1.0.0;

world runner {
    export init: func(params: list<u8>) -> result<_, string>;
    export load: func(state: list<u8>) -> result<_, string>;
    export intent: func(method: string, payload: list<u8>) -> result<_, string>;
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
}

export!(Component);
