//! Materialized, coalesced opening periods in UTC (`opening_hours_intervals`), for the "open at"
//! conditions.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("opening_hours_intervals", |table| {
            table.id();
            table
                .foreign_id("calendar_id")
                .references("opening_hours_calendars")
                .cascade_on_delete();
            // Denormalised so owner tables can correlate an EXISTS without a join.
            // `OPENING_HOURS_KEY_TYPE`: the `uuid-keys` / `ulid-keys` feature picks the columns.
            #[cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]
            table.morphs("owner");
            #[cfg(feature = "uuid-keys")]
            table.uuid_morphs("owner");
            #[cfg(feature = "ulid-keys")]
            table.ulid_morphs("owner");
            table.string("calendar_key").length(64);
            // UTC wall values; `date_time`, not `timestamp`, so no session timezone applies.
            table.date_time("opens_at");
            table.date_time("closes_at");
            table.timestamp("created_at").nullable();
            table
                .unique(["calendar_id", "opens_at"])
                .name("oh_intervals_calendar_opens_unique");
            table
                .index(["owner_type", "owner_id", "calendar_key", "opens_at", "closes_at"])
                .name("oh_intervals_owner_window_idx");
            table.index(["opens_at", "closes_at"]).name("oh_intervals_window_idx");
        })
        .await
}
