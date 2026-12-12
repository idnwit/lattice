# lattice-deck

Temporary Linux deck harness for R4.3 and R4.4.

The binary composes `lattice-deck-model` with the pure-Rust NSH adapter in `lattice-deck-ui`. A deterministic mock viewer emits a nontrivial vocabulary-v0 tree and consumes canonical input-event bytes behind a replaceable trait. This is the temporary host boundary that the WASM runtime and sync/RPC bridge replace in R4.5 and R4.6; the harness has no networking or WASM execution.

## Run and capture

```sh
cargo gc run -p lattice-deck --locked
bins/deck/capture.sh .generated/deck-renderer/deck.png
```

The capture script builds the binary, starts the extracted Xvfb server from the NSH spike when present, runs the harness with `GDK_BACKEND=x11` and `GSK_RENDERER=cairo`, captures the root window through `xwd`, converts it with ffmpeg's `xwd_pipe` decoder, and writes only to the caller-selected path. Screenshots and logs under `.generated/` are scratch output and are not committed. On a host with system GTK development packages the spike sysroot is unnecessary; otherwise `PKG_CONFIG_PATH` needs the spike sysroot exactly as in `.generated/nsh-spike/env.sh`.

`--width` and `--height` select the initial window size. The harness is Linux-only while NSH platform validation is limited to GTK 4 on X11/Xvfb.
