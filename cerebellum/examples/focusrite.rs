//! Shows, sets or stores the Focusrite's routing: the same routing, from the same table, that
//! cerebellum sets whenever the Focusrite appears.
//!
//! ```text
//! cargo run --release -p cerebellum --example focusrite -- show | set | store
//! ```
//!
//! `show` reads every route and marks those that differ from the table, and shows what feeds
//! the mixer's inputs, which the routing does not use. `set` sets the routes, which holds until the
//! Focusrite loses power. `store` sets them and stores them in the device, so it comes up with
//! them; each store wears its flash a little, so store once, not as a habit.

#[allow(dead_code)]
#[path = "../src/focusrite.rs"]
mod focusrite;

fn main() {
    let step = std::env::args().nth(1);
    let device = match focusrite::open() {
        Ok(Some(device)) => device,
        Ok(None) => panic!("the Scarlett 18i20 is not on the bus"),
        Err(e) => panic!("{e}"),
    };
    match step.as_deref() {
        Some("show") => print!("{}", focusrite::tables(&device).unwrap_or_else(|e| panic!("{e}"))),
        Some("set") => {
            focusrite::set(&device).unwrap_or_else(|e| panic!("{e}"));
            println!("Set, and read back as the table has it. It holds until the Focusrite loses power.");
        }
        Some("store") => {
            focusrite::store(&device).unwrap_or_else(|e| panic!("{e}"));
            println!(
                "Set, read back, and stored in the device. To see that it holds, switch the Focusrite\n\
                 off and on again, and run this with `show`."
            );
        }
        other => panic!("no such step {other:?}: give show, set or store"),
    }
}
