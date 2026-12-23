//! The HTML of the status page. Every value is a number, an address, or hex, so nothing a peer
//! sends reaches the page as text.

use crate::bounds::RELAY_STATUS_RELOAD;
use lattice_link_contract::NodeId;
use lattice_relay_proto::WorkerStatus;
use std::fmt::Write as _;

const TOKENS: &str = include_str!("../../../../docs/design-system/design/shared/tokens.css");
const STYLE: &str = include_str!("page.css");

/// Renders every worker with its clients under it (RB-26).
pub(super) fn render(workers: &[WorkerStatus<NodeId>]) -> String {
    let clients: usize = workers.iter().map(|worker| worker.clients().len()).sum();
    let mut out = format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width\">\
         <meta http-equiv=\"refresh\" content=\"{}\"><title>lattice-relay</title>\
         <style>{TOKENS}{STYLE}</style></head><body><h1>lattice-relay</h1>\
         <p>{} · {} · reloads by itself</p>\
         <table><thead><tr><th>Peer</th><th>Remote address</th><th>Protocol</th>\
         <th class=\"n\">Sent</th><th class=\"n\">Received</th></tr></thead><tbody>",
        RELAY_STATUS_RELOAD.as_secs(),
        count(workers.len(), "worker"),
        count(clients, "client"),
    );
    for worker in workers {
        let peer = format!("<td class=\"id\">{}</td>", worker.peer().to_hex());
        row(
            &mut out,
            &peer,
            &worker.address(),
            worker.sent(),
            worker.received(),
        );
        for client in worker.clients() {
            let peer = "<td class=\"client\">client</td>";
            row(
                &mut out,
                peer,
                &client.address(),
                client.sent(),
                client.received(),
            );
        }
    }
    if workers.is_empty() {
        out.push_str("<tr><td colspan=\"5\" class=\"client\">No worker is registered</td></tr>");
    }
    out.push_str("</tbody></table></body></html>");
    out
}

fn row(out: &mut String, peer: &str, address: &std::net::SocketAddr, sent: u64, received: u64) {
    // Err: writing into a `String` cannot fail.
    let _ok = write!(
        out,
        "<tr>{peer}<td class=\"id\">{address}</td><td>udp</td>\
         <td class=\"n\">{}</td><td class=\"n\">{}</td></tr>",
        grouped(sent),
        grouped(received),
    );
}

fn count(number: usize, noun: &str) -> String {
    let plural = if number == 1 { "" } else { "s" };
    format!("{number} {noun}{plural}")
}

/// `1234567` as `1,234,567`.
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::with_capacity(digits.len().saturating_mul(2));
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && digits.len().saturating_sub(index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_group_by_thousands() {
        for (number, want) in [
            (0, "0"),
            (999, "999"),
            (1_000, "1,000"),
            (12_345, "12,345"),
            (1_234_567, "1,234,567"),
        ] {
            assert_eq!(grouped(number), want);
        }
    }

    #[test]
    fn an_empty_relay_says_so_and_holds_no_script() {
        let page = render(&[]);
        assert!(page.contains("0 workers · 0 clients"));
        assert!(page.contains("No worker is registered"));
        assert!(!page.contains("<script"), "case=rb_27");
    }
}
