//! Deterministic delta compression benchmark corpus for shell, TUI, and coding-agent workloads.
#![expect(
    clippy::expect_used,
    clippy::cast_possible_truncation,
    clippy::print_stdout,
    reason = "benchmark corpus uses deterministic fixed-size synthetic inputs and prints a report table"
)]

use std::time::{Duration, Instant};

use lattice_sync_state::{Batch, DeltaOp, Op, Path, Segment, encode_batch};
use lattice_terminal_common::{TerminalState, ViewerLogic, encode_terminal_state};
use lattice_terminal_emulator::Emulator;
use lattice_terminal_grid::{
    GridOp, Snapshot, apply_patch, apply_patch_v2_bytes, diff_snapshots, encode_patch,
    encode_patch_v2, encode_snapshot,
};

struct ScenarioStep {
    prev: Snapshot,
    next: Snapshot,
}

#[derive(Default)]
struct ScenarioMetrics {
    steps: usize,
    init_v1_bytes: usize,
    init_v2_bytes: usize,
    steady_steps: usize,
    steady_root_set_bytes: usize,
    total_v1_bytes: usize,
    steady_v1_bytes: usize,
    total_v2_bytes: usize,
    steady_v2_bytes: usize,
    steady_domain_batch_bytes: usize,
    replace_fallbacks: usize,
    steady_ops: usize,
    total_diff_ns: u128,
}

fn collect_vt_steps(cols: u32, rows: u32, chunks: &[Vec<u8>]) -> Vec<ScenarioStep> {
    let mut emu = Emulator::new(cols, rows).expect("valid size");
    let mut prev = emu.snapshot().expect("initial snapshot");
    let mut steps = Vec::with_capacity(chunks.len());
    for (i, bytes) in chunks.iter().enumerate() {
        let now = Duration::from_millis((i as u64 + 1) * 16);
        emu.feed(bytes, now).expect("feed");
        let next = emu.snapshot().expect("snapshot");
        if next != prev {
            steps.push(ScenarioStep {
                prev,
                next: next.clone(),
            });
            prev = next;
        }
    }
    steps
}

fn root_set_batch_bytes(snap: &Snapshot) -> usize {
    let state =
        TerminalState::try_new(snap.clone(), "bench".to_owned(), "none".to_owned(), 0, 0, 0)
            .expect("valid terminal state");
    let batch = Batch::new(vec![DeltaOp::new(Path::root(), Op::Set(state.to_node()))]);
    encode_batch(&batch).len()
}

fn domain_patch_batch_bytes(payload: Vec<u8>) -> usize {
    let path = Path::new(vec![Segment::key("screen")]);
    let batch = Batch::new(vec![DeltaOp::new(path, Op::DomainPatch { payload })]);
    encode_batch(&batch).len()
}

fn measure_scenario(steps: &[ScenarioStep]) -> ScenarioMetrics {
    let mut m = ScenarioMetrics {
        steps: steps.len(),
        ..ScenarioMetrics::default()
    };
    let mut last_snap = None;
    for (idx, step) in steps.iter().enumerate() {
        let prev_bytes = encode_snapshot(&step.prev);
        let next_bytes = encode_snapshot(&step.next);
        let root_b = root_set_batch_bytes(&step.next);

        let t0 = Instant::now();
        let patch = diff_snapshots(&step.prev, &step.next).expect("step has diff");
        m.total_diff_ns += t0.elapsed().as_nanos();

        let applied = apply_patch(&step.prev, &patch).expect("patch applies");
        assert_eq!(applied, step.next, "diff oracle mismatch");

        let v1_bytes = encode_patch(&patch);
        let v2_bytes = encode_patch_v2(&prev_bytes, &patch);
        let applied_v2 = apply_patch_v2_bytes(&prev_bytes, &v2_bytes).expect("v2 applies");
        assert_eq!(applied_v2, next_bytes, "v2 oracle mismatch");

        let batch_b = domain_patch_batch_bytes(v2_bytes.clone());
        m.total_v1_bytes += v1_bytes.len();
        m.total_v2_bytes += v2_bytes.len();
        if idx == 0 {
            m.init_v1_bytes = v1_bytes.len();
            m.init_v2_bytes = v2_bytes.len();
        } else {
            m.steady_steps += 1;
            m.steady_root_set_bytes += root_b;
            m.steady_v1_bytes += v1_bytes.len();
            m.steady_v2_bytes += v2_bytes.len();
            m.steady_domain_batch_bytes += batch_b;
            m.steady_ops += patch.ops().len();
        }
        if patch
            .ops()
            .iter()
            .any(|op| matches!(op, GridOp::Replace(_)))
        {
            m.replace_fallbacks += 1;
        }
        last_snap = Some(applied);
    }
    if let Some(snap) = last_snap {
        let state = TerminalState::try_new(snap, "bench".to_owned(), "none".to_owned(), 0, 0, 0)
            .expect("valid state");
        let mut viewer = ViewerLogic::default();
        viewer
            .load(&encode_terminal_state(&state))
            .expect("viewer loads");
        let _ = viewer.tree();
    }
    m
}

// --- Generators ---

fn gen_typing_chunks() -> Vec<Vec<u8>> {
    let mut chunks = vec![b"\x1b[32muser@host\x1b[0m:\x1b[34m~/lattice\x1b[0m$ ".to_vec()];
    for &b in b"cargo gc test --workspace --all-features --locked" {
        chunks.push(vec![b]);
    }
    chunks
}

fn gen_line_edit_chunks() -> Vec<Vec<u8>> {
    let mut chunks =
        vec![b"\x1b[32muser@host\x1b[0m$ git commit -m \"feat: initial draft\"".to_vec()];
    for _ in 0..10 {
        chunks.push(b"\x08 \x08".to_vec());
    }
    chunks.push(b"\x1b[12D\x1b[Kfix: typo\"".to_vec());
    chunks.push(
        b"\r\x1b[32muser@host\x1b[0m$ cargo gc clippy --workspace -- -D warnings\x1b[K".to_vec(),
    );
    chunks
}

fn gen_git_status_chunks() -> Vec<Vec<u8>> {
    let mut chunks = Vec::new();
    let mut pre = Vec::new();
    for i in 0..18 {
        pre.extend_from_slice(
            format!("user@host:~/lattice$ echo line {i}\r\nline {i}\r\n").as_bytes(),
        );
    }
    chunks.push(pre);
    for burst in 0..3 {
        let mut buf = b"On branch main\r\nChanges not staged for commit:\r\n".to_vec();
        for i in 0..10 {
            let line = format!(
                "\x1b[32m\tmodified:   crates/apps/terminal-grid/src/mod_{burst}_{i}.rs\x1b[0m\r\n"
            );
            buf.extend_from_slice(line.as_bytes());
        }
        chunks.push(buf);
    }
    chunks
}

fn gen_bulk_grep_chunks(lines: usize, chunk_lines: usize) -> Vec<Vec<u8>> {
    let mut chunks = Vec::new();
    for start in (0..lines).step_by(chunk_lines) {
        let mut buf = Vec::new();
        for i in start..(start + chunk_lines).min(lines) {
            let line = format!(
                "\x1b[35mcrates/sync/state/src/op_{i:03}.rs\x1b[0m:\x1b[32m{}\x1b[0m: pub fn \x1b[1;31mdiff\x1b[0m_{i}()\r\n",
                i * 7 + 1
            );
            buf.extend_from_slice(line.as_bytes());
        }
        chunks.push(buf);
    }
    chunks
}

fn gen_clear_screen_chunks() -> Vec<Vec<u8>> {
    let mut init = Vec::new();
    for i in 0..24 {
        init.extend_from_slice(
            format!("\x1b[34mline {i:02}:\x1b[0m sample output content for clear test\r\n")
                .as_bytes(),
        );
    }
    vec![
        init,
        b"\x1b[2J\x1b[H".to_vec(),
        b"\x1b[32muser@host\x1b[0m$ ".to_vec(),
    ]
}

fn gen_vim_scroll_chunks() -> Vec<Vec<u8>> {
    let mut chunks = Vec::new();
    let mut init = b"\x1b[?1049h\x1b[2J\x1b[1;1H\x1b[7m main.rs | diff.rs \x1b[K\x1b[0m".to_vec();
    for r in 2..=22 {
        let line = format!(
            "\x1b[{r};1H\x1b[33m{r:4}\x1b[0m \x1b[34mfn\x1b[0m step_{r}(x: \x1b[36musize\x1b[0m) -> \x1b[36mbool\x1b[0m {{ x > {r} }}"
        );
        init.extend_from_slice(line.as_bytes());
    }
    init.extend_from_slice(b"\x1b[23;1H\x1b[7m NORMAL | diff.rs | 1:1 \x1b[K\x1b[0m\x1b[2;6H");
    chunks.push(init);

    for step in 1..=10 {
        let line_no = 22 + step;
        let scroll = format!(
            "\x1b[2;22r\x1b[22;1H\n\x1b[33m{line_no:4}\x1b[0m \x1b[34mfn\x1b[0m step_{line_no}(x: \x1b[36musize\x1b[0m) -> \x1b[36mbool\x1b[0m {{ x > {line_no} }}\x1b[r\x1b[23;1H\x1b[7m NORMAL | diff.rs | {step}:1 \x1b[K\x1b[0m\x1b[22;6H"
        );
        chunks.push(scroll.into_bytes());
    }
    chunks
}

fn gen_htop_chunks() -> Vec<Vec<u8>> {
    let mut chunks = Vec::new();
    let mut init = b"\x1b[?1049h\x1b[2J".to_vec();
    for c in 1..=4 {
        init.extend_from_slice(
            format!("\x1b[{c};1H\x1b[36mCPU{c}\x1b[0m [\x1b[32m||||||||||          \x1b[0m 42.0%]")
                .as_bytes(),
        );
    }
    init.extend_from_slice(
        b"\x1b[6;1H\x1b[7m  PID USER      CPU%  MEM%   TIME+  Command\x1b[K\x1b[0m",
    );
    for r in 7..=22 {
        init.extend_from_slice(
            format!(
                "\x1b[{r};1H{:5} worker    1.2   0.4   0:12.{:02} latticed --worker",
                1000 + r,
                r
            )
            .as_bytes(),
        );
    }
    chunks.push(init);

    for tick in 1..=10 {
        let mut frame = Vec::new();
        for c in 1..=4 {
            let pct = (tick * 7 + c * 11) % 99;
            frame.extend_from_slice(format!("\x1b[{c};27H{pct:2}.0%").as_bytes());
        }
        for r in 7..=16 {
            let cpu = (tick + r) % 9;
            frame.extend_from_slice(
                format!(
                    "\x1b[{r};18H{cpu}.{}   0.4   0:12.{:02}",
                    (tick * 3) % 10,
                    (r + tick) % 60
                )
                .as_bytes(),
            );
        }
        chunks.push(frame);
    }
    chunks
}

fn gen_tmux_split_chunks() -> Vec<Vec<u8>> {
    let mut chunks = Vec::new();
    let mut init = b"\x1b[?1049h\x1b[2J".to_vec();
    for r in 1..=23 {
        init.extend_from_slice(
            format!(
                "\x1b[{r};1Hleft log line {r:02}                      \x1b[36m|\x1b[0m \x1b[34mfn\x1b[0m right_pane_{r:02}() {{}}"
            )
            .as_bytes(),
        );
    }
    init.extend_from_slice(
        b"\x1b[24;1H\x1b[42;30m [0] 0:bash*                                          12:00 \x1b[0m",
    );
    chunks.push(init);

    for step in 1..=10 {
        let mut frame = Vec::new();
        for r in 1..=22 {
            let line = r + step;
            frame.extend_from_slice(
                format!("\x1b[{r};1Hleft log line {line:02}                      ").as_bytes(),
            );
        }
        frame.extend_from_slice(
            format!(
                "\x1b[23;1Hleft log line {:02}                      ",
                23 + step
            )
            .as_bytes(),
        );
        chunks.push(frame);
    }
    chunks
}

fn gen_agent_chat_scroll_chunks() -> Vec<Vec<u8>> {
    // Coding agent (Codex / AGY / OpenCode):
    // Rows 1..=2: fixed top header (model + token counter)
    // Rows 3..=20: scrollable chat viewport (tool calls + assistant text)
    // Rows 21..=24: fixed input box + status footer
    let mut chunks = Vec::new();
    let mut init = b"\x1b[?1049h\x1b[2J".to_vec();
    init.extend_from_slice(
        b"\x1b[1;1H\x1b[1;36m lattice-agent \x1b[0m| repo: lattice | tokens: 12.4k\x1b[K",
    );
    init.extend_from_slice(b"\x1b[2;1H\x1b[90m--------------------------------------------------------------------------------\x1b[0m");
    for r in 3..=20 {
        init.extend_from_slice(
            format!("\x1b[{r};1H\x1b[32m>\x1b[0m assistant message line {r:02}: analyzing crates/apps/terminal-grid/src/diff.rs").as_bytes(),
        );
    }
    init.extend_from_slice(b"\x1b[21;1H\x1b[90m+------------------------------------------------------------------------------+\x1b[0m");
    init.extend_from_slice(b"\x1b[22;1H\x1b[90m|\x1b[0m > Ask anything...                                                            \x1b[90m|\x1b[0m");
    init.extend_from_slice(b"\x1b[23;1H\x1b[90m+------------------------------------------------------------------------------+\x1b[0m");
    init.extend_from_slice(b"\x1b[24;1H\x1b[33m* Streaming\x1b[0m | 1.2s | Esc to cancel");
    chunks.push(init);

    let spinners = ['|', '/', '-', '\\'];
    for step in 1..=12 {
        let spin = spinners[step % spinners.len()];
        let tok = 124 + step * 3;
        let line_id = 20 + step;
        let frame = format!(
            "\x1b[3;20r\x1b[20;1H\n\x1b[32m>\x1b[0m streamed token line {line_id:02}: optimizing scroll + coalescing\x1b[r\x1b[1;45H{}.{}k\x1b[24;1H\x1b[33m{spin} Streaming\x1b[0m | 1.{step}s",
            tok / 10,
            tok % 10
        );
        chunks.push(frame.into_bytes());
    }
    chunks
}

fn gen_agent_noisy_shift_chunks() -> Vec<Vec<u8>> {
    // Chat viewport shifts up by 2 rows AND 1 interior row (tool status) mutates in-place.
    let mut chunks = gen_agent_chat_scroll_chunks()
        .drain(..1)
        .collect::<Vec<_>>();
    for step in 1..=8 {
        let id_a = 20 + step * 2;
        let id_b = id_a + 1;
        let frame = format!(
            "\x1b[3;20r\x1b[20;1H\x1b[2S\x1b[19;1H  \x1b[34m[tool]\x1b[0m cargo test step {id_a}\x1b[20;1H  \x1b[32m[ok]\x1b[0m   passed {id_b} assertions\x1b[r\x1b[10;3H\x1b[32m[done]\x1b[0m"
        );
        chunks.push(frame.into_bytes());
    }
    chunks
}

fn gen_agent_multi_region_chunks() -> Vec<Vec<u8>> {
    // Multiple changed & unchanged spans on the same rows (tool cards, badges, counts).
    let mut chunks = Vec::new();
    let mut init = b"\x1b[?1049h\x1b[2J".to_vec();
    for r in 1..=16 {
        init.extend_from_slice(
            format!(
                "\x1b[{r};1H\x1b[90m|\x1b[0m \x1b[33m[..]\x1b[0m edit  crates/apps/terminal-grid/src/file_{r:02}.rs   \x1b[32m+00\x1b[0m \x1b[31m-00\x1b[0m \x1b[90m|\x1b[0m"
            )
            .as_bytes(),
        );
    }
    chunks.push(init);

    for tick in 1..=8 {
        let mut frame = Vec::new();
        for r in 1..=16 {
            let plus = (tick * 3 + r) % 90;
            let minus = (tick + r * 2) % 40;
            let badge = if (r + tick) % 2 == 0 { "ok" } else { ".." };
            frame.extend_from_slice(
                format!("\x1b[{r};4H{badge}\x1b[{r};55H+{plus:02}\x1b[{r};59H-{minus:02}")
                    .as_bytes(),
            );
        }
        chunks.push(frame);
    }
    chunks
}

fn gen_truecolor_bar_chunks() -> Vec<Vec<u8>> {
    let mut chunks = Vec::new();
    for step in 1..=10 {
        let filled = step * 8;
        let mut buf = b"\x1b[1;1H".to_vec();
        for col in 0..filled {
            let r = ((col * 255) / 80) as u8;
            let g = (255 - (col * 255) / 80) as u8;
            let s = format!("\x1b[38;2;{r};{g};128m\u{2588}");
            buf.extend_from_slice(s.as_bytes());
        }
        buf.extend_from_slice(b"\x1b[0m\x1b[K");
        chunks.push(buf);
    }
    chunks
}

fn gen_agent_dual_scroll_chunks() -> Vec<Vec<u8>> {
    // Two stacked scrollable regions: chat (rows 2..=12) + tool log (rows 14..=21).
    let mut chunks = Vec::new();
    let mut init = b"\x1b[?1049h\x1b[2J\x1b[1;1H\x1b[1;36m agent | dual-pane \x1b[0m".to_vec();
    for r in 2..=12 {
        init.extend_from_slice(
            format!("\x1b[{r};1H\x1b[32m>\x1b[0m chat turn {r:02}: streaming reasoning about terminal delta sync").as_bytes(),
        );
    }
    init.extend_from_slice(b"\x1b[13;1H\x1b[90m--- tool output: cargo test ----------------------------------------------------\x1b[0m");
    for r in 14..=21 {
        init.extend_from_slice(
            format!(
                "\x1b[{r};1H\x1b[34mtest\x1b[0m terminal_grid::case_{r:02} ... \x1b[32mok\x1b[0m"
            )
            .as_bytes(),
        );
    }
    init.extend_from_slice(b"\x1b[22;1H\x1b[90m+------------------------------------------------------------------------------+\x1b[0m");
    init.extend_from_slice(b"\x1b[23;1H\x1b[90m|\x1b[0m > prompt                                                                     \x1b[90m|\x1b[0m");
    init.extend_from_slice(b"\x1b[24;1H\x1b[90m+------------------------------------------------------------------------------+\x1b[0m");
    chunks.push(init);

    for step in 1..=8 {
        let c_id = 12 + step;
        let t_id = 21 + step * 2;
        let frame = format!(
            "\x1b[2;12r\x1b[12;1H\n\x1b[32m>\x1b[0m chat turn {c_id:02}: waiting on test suite results\x1b[14;21r\x1b[21;1H\x1b[2S\x1b[20;1H\x1b[34mtest\x1b[0m terminal_grid::case_{t_id:02} ... \x1b[32mok\x1b[0m\x1b[21;1H\x1b[34mtest\x1b[0m terminal_grid::case_{:02} ... \x1b[32mok\x1b[0m\x1b[r",
            t_id + 1
        );
        chunks.push(frame.into_bytes());
    }
    chunks
}

fn gen_agent_sidebar_chat_chunks() -> Vec<Vec<u8>> {
    // Left chat pane (cols 1..=58) scrolls while right task sidebar (cols 60..=80) is static.
    let mut chunks = Vec::new();
    let mut init = b"\x1b[?1049h\x1b[2J".to_vec();
    for r in 1..=23 {
        init.extend_from_slice(
            format!(
                "\x1b[{r};1H\x1b[32m>\x1b[0m chat msg {r:02}: diffing terminal grid state           \x1b[90m|\x1b[0m [x] task {r:02}"
            )
            .as_bytes(),
        );
    }
    init.extend_from_slice(b"\x1b[24;1H\x1b[7m Ask agent...                                             | 23/23 done      \x1b[0m");
    chunks.push(init);

    for step in 1..=8 {
        let mut frame = Vec::new();
        for r in 1..=23 {
            let id = r + step;
            frame.extend_from_slice(
                format!("\x1b[{r};1H\x1b[32m>\x1b[0m chat msg {id:02}: diffing terminal grid state           ")
                    .as_bytes(),
            );
        }
        chunks.push(frame);
    }
    chunks
}

#[test]
fn delta_corpus_report() {
    let scenarios: Vec<(&str, Vec<Vec<u8>>)> = vec![
        ("A1_typing", gen_typing_chunks()),
        ("A2_line_edit", gen_line_edit_chunks()),
        ("A3_git_status", gen_git_status_chunks()),
        ("A4_bulk_grep", gen_bulk_grep_chunks(120, 6)),
        ("A5_clear_screen", gen_clear_screen_chunks()),
        ("B1_vim_scroll", gen_vim_scroll_chunks()),
        ("B2_htop_sparse", gen_htop_chunks()),
        ("B3_tmux_split", gen_tmux_split_chunks()),
        ("D1_agent_chat_scroll", gen_agent_chat_scroll_chunks()),
        ("D2_agent_noisy_shift", gen_agent_noisy_shift_chunks()),
        ("D3_agent_multi_region", gen_agent_multi_region_chunks()),
        ("D4_agent_dual_scroll", gen_agent_dual_scroll_chunks()),
        ("D5_agent_sidebar_chat", gen_agent_sidebar_chat_chunks()),
        ("C2_truecolor_bar", gen_truecolor_bar_chunks()),
    ];

    println!();
    println!(
        "| scenario | steps | init_v1->v2 | steady_root_B | steady_v1_B | steady_v2_B | steady_batch_B | savings_% | total_v1->v2 | steady_ops | diff_us |"
    );
    println!("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");

    for (name, chunks) in scenarios {
        let steps = collect_vt_steps(80, 24, &chunks);
        let m = measure_scenario(&steps);
        let n = m.steps.max(1);
        let sn = m.steady_steps.max(1);
        let steady_root = m.steady_root_set_bytes / sn;
        let steady_v1 = m.steady_v1_bytes / sn;
        let steady_v2 = m.steady_v2_bytes / sn;
        let steady_batch = m.steady_domain_batch_bytes / sn;
        let savings = if m.steady_root_set_bytes > 0 {
            100.0 * (1.0 - (m.steady_domain_batch_bytes as f64 / m.steady_root_set_bytes as f64))
        } else {
            0.0
        };
        let steady_ops = m.steady_ops as f64 / sn as f64;
        let diff_us = (m.total_diff_ns / n as u128) / 1000;
        println!(
            "| {name} | {} | {}->{} | {steady_root} | {steady_v1} | {steady_v2} | {steady_batch} | {savings:.1}% | {}->{} | {steady_ops:.1} | {diff_us} |",
            m.steps, m.init_v1_bytes, m.init_v2_bytes, m.total_v1_bytes, m.total_v2_bytes
        );
    }
}
