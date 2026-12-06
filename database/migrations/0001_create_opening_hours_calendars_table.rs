//! One named calendar per owner and key (`opening_hours_calendars`).

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("opening_hours_calendars", |table| {
            table.id();
            // `OPENING_HOURS_KEY_TYPE`: the `uuid-keys` / `ulid-keys` feature picks the columns.
            #[cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]
            table.morphs("owner");
            #[cfg(feature = "uuid-keys")]
            table.uuid_morphs("owner");
            #[cfg(feature = "ulid-keys")]
            table.ulid_morphs("owner");
            table.string("key").length(64).default("default");
            table.string("label").length(191).nullable();
            // IANA identifier; null defers to the owner hook, then config, then UTC.
            table.string("timezone").length(64).nullable();
            table.integer("revision").unsigned().default("0");
            table.jsonb("meta").nullable();
            table.timestamps();
            table.soft_deletes();
            table
                .unique(["owner_type", "owner_id", "key"])
                .name("opening_hours_calendars_owner_key_unique");
        })
        .await
}
