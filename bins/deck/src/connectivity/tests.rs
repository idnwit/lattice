use super::*;
use lattice_link::RelayError;

fn status(registration: Registration) -> RelayStatus {
    RelayStatus::home("192.0.2.1:7400".parse().unwrap(), None, registration)
}

/// specs/02-connectivity.md, rules 25 and 27: each registration maps to its report; a
/// stopped one keeps its code; no answer yet is no keepalive.
#[test]
fn home_statuses_map_to_tracker_reports() {
    let observed = "203.0.113.24:51820".parse().unwrap();
    let cases = [
        (Registration::Registering, HomeReport::Registering),
        (
            Registration::Registered { observed },
            HomeReport::Registered,
        ),
        (
            Registration::Failed(RelayError::IdChanged),
            HomeReport::Failed("relay.id_changed"),
        ),
    ];
    for (registration, want) in cases {
        let got = home_report(&status(registration), None);
        assert_eq!(got, (want, None, false), "case={registration:?}");
    }
}

/// Rule 28: the result stamp is `HH:MM:SS`.
#[test]
fn the_result_stamp_is_the_time_of_day() {
    let cases = [
        (0, "00:00:00"),
        (37_442, "10:24:02"),
        (86_399 + 86_400 * 3, "23:59:59"),
    ];
    for (secs, want) in cases {
        assert_eq!(clock(Duration::from_secs(secs)), want, "case={secs}");
    }
}
