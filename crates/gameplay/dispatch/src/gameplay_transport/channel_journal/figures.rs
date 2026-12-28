//! How the background save keeps up, in numbers: no name, no Character and no item.
pub use crate::durability::Spread;
#[cfg(test)]
#[allow(unused_imports)]
use std::time::Duration;
#[cfg(test)]
#[allow(unused_imports)]
use tokio::time::Instant;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::figures::Figures;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn the_figures_of_two_groups() {
        let start = Instant::now();
        let mut figures = Figures::new(start);
        assert_eq!(figures.mean_group_tenths(), 0);
        assert_eq!(figures.lag.percentile(99), Duration::ZERO);
        let now = start + Duration::from_secs(4);
        let two = [start, start + Duration::from_secs(3)];
        figures.group(now, two.into_iter(), Duration::from_micros(40));
        figures.group(now, [now].into_iter(), Duration::from_micros(1_000));
        assert_eq!((figures.saved, figures.groups), (3, 2));
        assert_eq!(figures.mean_group_tenths(), 15);
        assert_eq!(
            figures.transaction.percentile(50),
            Duration::from_micros(40)
        );
        let close = |found: Duration, wanted: Duration| {
            found <= wanted && wanted - found <= wanted.mul_f64(0.032)
        };
        assert!(close(
            figures.transaction.percentile(99),
            Duration::from_millis(1)
        ));
        assert!(close(figures.lag.percentile(50), Duration::from_secs(1)));
        assert!(close(figures.lag.percentile(99), Duration::from_secs(4)));
    }
}
