//! Busy-period sources.

use std::sync::Arc;

use laravel::time::Timestamp;
use package_toolkit_for_rust_laravel::async_trait;

use crate::availability::BusyPeriod;
use crate::error::OpeningHoursError;

/// Supplies what is already booked between two instants.
#[async_trait]
pub trait BusyPeriodProvider: Send + Sync {
    /// The busy periods overlapping `[start, end)` (more is fine: availability filters).
    ///
    /// # Errors
    ///
    /// When the source fails.
    async fn busy_periods_between(
        &self,
        start: Timestamp,
        end: Timestamp,
    ) -> Result<Vec<BusyPeriod>, OpeningHoursError>;
}

/// Nothing is booked.
#[derive(Debug, Clone, Copy, Default)]
pub struct NullBusyPeriodProvider;

#[async_trait]
impl BusyPeriodProvider for NullBusyPeriodProvider {
    async fn busy_periods_between(
        &self,
        _start: Timestamp,
        _end: Timestamp,
    ) -> Result<Vec<BusyPeriod>, OpeningHoursError> {
        Ok(Vec::new())
    }
}

/// A fixed list.
#[derive(Debug, Clone, Default)]
pub struct ArrayBusyPeriodProvider {
    periods: Vec<BusyPeriod>,
}

impl ArrayBusyPeriodProvider {
    /// The list.
    #[must_use]
    pub fn new(periods: impl IntoIterator<Item = BusyPeriod>) -> Self {
        Self {
            periods: periods.into_iter().collect(),
        }
    }
}

#[async_trait]
impl BusyPeriodProvider for ArrayBusyPeriodProvider {
    async fn busy_periods_between(
        &self,
        start: Timestamp,
        end: Timestamp,
    ) -> Result<Vec<BusyPeriod>, OpeningHoursError> {
        Ok(self
            .periods
            .iter()
            .filter(|period| period.overlaps(start.as_second(), end.as_second()))
            .cloned()
            .collect())
    }
}

type Callback = dyn Fn(Timestamp, Timestamp) -> Vec<BusyPeriod> + Send + Sync;

/// A closure called with the window.
#[derive(Clone)]
pub struct ClosureBusyPeriodProvider {
    callback: Arc<Callback>,
}

impl ClosureBusyPeriodProvider {
    /// The closure.
    pub fn new(callback: impl Fn(Timestamp, Timestamp) -> Vec<BusyPeriod> + Send + Sync + 'static) -> Self {
        Self {
            callback: Arc::new(callback),
        }
    }
}

impl std::fmt::Debug for ClosureBusyPeriodProvider {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ClosureBusyPeriodProvider")
    }
}

#[async_trait]
impl BusyPeriodProvider for ClosureBusyPeriodProvider {
    async fn busy_periods_between(
        &self,
        start: Timestamp,
        end: Timestamp,
    ) -> Result<Vec<BusyPeriod>, OpeningHoursError> {
        Ok((self.callback)(start, end))
    }
}

/// Several sources, in order.
#[derive(Clone, Default)]
pub struct CompositeBusyPeriodProvider {
    providers: Vec<Arc<dyn BusyPeriodProvider>>,
}

impl CompositeBusyPeriodProvider {
    /// No source yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// One more source.
    #[must_use]
    pub fn with(mut self, provider: impl BusyPeriodProvider + 'static) -> Self {
        self.providers.push(Arc::new(provider));
        self
    }
}

impl std::fmt::Debug for CompositeBusyPeriodProvider {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CompositeBusyPeriodProvider")
            .field("providers", &self.providers.len())
            .finish()
    }
}

#[async_trait]
impl BusyPeriodProvider for CompositeBusyPeriodProvider {
    async fn busy_periods_between(
        &self,
        start: Timestamp,
        end: Timestamp,
    ) -> Result<Vec<BusyPeriod>, OpeningHoursError> {
        let mut periods = Vec::new();
        for provider in &self.providers {
            periods.extend(provider.busy_periods_between(start, end).await?);
        }
        Ok(periods)
    }
}
