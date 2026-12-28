//! An experiment: two groups of filters, one blocks and one permits for good. Which one wins, if both have the highest weight?

use std::io;
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use super::filter::{Condition, Direction, Filters, Verdict};

pub fn compare() -> io::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?;
    let conditions = [Condition::ToPort(address.port())];
    const TCP_ONLY: &str = "a connection within this PC";
    println!("{TCP_ONLY}: {}", TcpStream::connect(address).is_ok());
    for (permit_weight, block_weight) in [(0xffff, 0xffff), (0xffff, 0xfffe), (0xfffe, 0xffff)] {
        for permit_comes_first in [true, false] {
            for (permit_number, block_number) in
                [(1, u128::MAX), (u128::MAX, 1), (0x5555 << 112, 0xaaaa << 112), (0xaaaa << 112, 0x5555 << 112)]
            {
                let permit = || {
                    let mut filters = Filters::with_weight(permit_number, permit_weight)?;
                    filters.add(Verdict::PermitForGood, 12, Direction::Out, &conditions)?;
                    io::Result::Ok(filters)
                };
                let block = || {
                    let mut filters = Filters::with_weight(block_number, block_weight)?;
                    filters.add(Verdict::Block, 0, Direction::Out, &conditions)?;
                    io::Result::Ok(filters)
                };
                let _both = if permit_comes_first {
                    let first = permit()?;
                    [first, block()?]
                } else {
                    let first = block()?;
                    [first, permit()?]
                };
                let is_open = TcpStream::connect_timeout(&address, Duration::from_millis(500)).is_ok();
                println!(
                    "weights: permit {permit_weight:x}, block {block_weight:x}; the permit {}, its number is {}: {}",
                    if permit_comes_first { "came first" } else { "came last" },
                    if permit_number < block_number { "lower" } else { "higher" },
                    if is_open { "the permit wins" } else { "the block wins" },
                );
            }
        }
    }
    Ok(())
}
