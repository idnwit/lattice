//! Random two-word titles of new tabs, such as `Brave Otter` (AP-34, AP-35).

const ADJECTIVES: [&str; 32] = [
    "Agile", "Amber", "Bold", "Brave", "Bright", "Brisk", "Calm", "Clever", "Cosmic", "Cozy",
    "Daring", "Eager", "Fuzzy", "Gentle", "Golden", "Happy", "Humble", "Jolly", "Keen", "Kind",
    "Lively", "Lucky", "Mellow", "Mighty", "Nimble", "Noble", "Quick", "Quiet", "Silver", "Sunny",
    "Swift", "Witty",
];

const ANIMALS: [&str; 64] = [
    "Alpaca", "Badger", "Beaver", "Bison", "Bobcat", "Camel", "Cheetah", "Cobra", "Condor",
    "Cougar", "Coyote", "Crane", "Dolphin", "Eagle", "Falcon", "Ferret", "Finch", "Fox", "Gazelle",
    "Gecko", "Gibbon", "Giraffe", "Hamster", "Hare", "Hawk", "Hedgehog", "Heron", "Ibex", "Iguana",
    "Jackal", "Jaguar", "Kestrel", "Koala", "Lemur", "Leopard", "Lion", "Llama", "Lynx", "Magpie",
    "Marmot", "Meerkat", "Mongoose", "Moose", "Narwhal", "Ocelot", "Octopus", "Orca", "Osprey",
    "Otter", "Owl", "Panda", "Panther", "Penguin", "Puffin", "Rabbit", "Raccoon", "Raven",
    "Salmon", "Seal", "Sparrow", "Tiger", "Turtle", "Walrus", "Wolf",
];

const PAIRS: usize = ADJECTIVES.len() * ANIMALS.len();

/// The title that `seed` selects, or the next one that is not in `taken`.
///
/// With every pair taken it repeats the selected one.
pub(super) fn pick(seed: u64, taken: &[&str]) -> String {
    let start = (seed % PAIRS as u64) as usize;
    (0..PAIRS)
        .map(|step| title((start + step) % PAIRS))
        .find(|title| !taken.contains(&title.as_str()))
        .unwrap_or_else(|| title(start))
}

fn title(pair: usize) -> String {
    let adjective = ADJECTIVES[pair / ANIMALS.len() % ADJECTIVES.len()];
    let animal = ANIMALS[pair % ANIMALS.len()];
    format!("{adjective} {animal}")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{PAIRS, pick, title};

    #[test]
    fn a_title_is_an_adjective_and_an_animal_ap_34() {
        assert_eq!(pick(0, &[]), "Agile Alpaca");
        assert_eq!(pick(PAIRS as u64 - 1, &[]), "Witty Wolf");
        assert_eq!(pick(PAIRS as u64, &[]), "Agile Alpaca");
        let all: BTreeSet<String> = (0..PAIRS).map(title).collect();
        assert_eq!(all.len(), PAIRS, "case=distinct");
    }

    #[test]
    fn a_taken_title_is_skipped_ap_35() {
        assert_eq!(pick(0, &["Agile Alpaca", "Agile Badger"]), "Agile Beaver");
        assert_eq!(pick(PAIRS as u64 - 1, &["Witty Wolf"]), "Agile Alpaca");
    }

    #[test]
    fn a_title_repeats_only_when_every_pair_is_taken_ap_35() {
        let all: Vec<String> = (0..PAIRS).map(title).collect();
        let taken: Vec<&str> = all.iter().map(String::as_str).collect();
        assert_eq!(pick(3, &taken), title(3));
        assert_eq!(pick(3, &taken[1..]), title(0));
    }
}
