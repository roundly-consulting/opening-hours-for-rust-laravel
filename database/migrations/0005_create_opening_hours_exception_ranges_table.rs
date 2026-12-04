//! The ranges of an exception (`opening_hours_exception_ranges`).

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("opening_hours_exception_ranges", |table| {
            table.id();
            table
                .foreign_id("exception_rule_id")
                .references("opening_hours_exception_rules")
                .cascade_on_delete();
            table.small_integer("start_minute").unsigned();
            table.small_integer("end_minute").unsigned();
            table.small_integer("capacity").unsigned().nullable();
            table.string("label").length(191).nullable();
            table.jsonb("meta").nullable();
            table.small_integer("position").unsigned().default("0");
            table.timestamps();
            table.index(["exception_rule_id"]).name("oh_exception_ranges_rule_idx");
        })
        .await
}
