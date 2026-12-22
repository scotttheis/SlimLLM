//! Seed rule (the image design notes "Seeds"): random in 1..=2_147_483_647, never one already used.

const MAX_SEED: u32 = 2_147_483_647;

/// A fresh seed that is not in `used`.
pub fn new_seed(used: &[u32]) -> u32 {
    new_seed_with(rand::random::<u32>, used)
}

/// Same, with the random source passed in (for tests).
pub fn new_seed_with(mut rng_value: impl FnMut() -> u32, used: &[u32]) -> u32 {
    loop {
        let seed = 1 + rng_value() % MAX_SEED;
        if !used.contains(&seed) {
            return seed;
        }
    }
}
