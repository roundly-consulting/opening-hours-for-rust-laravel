//! The ranges of a weekly schedule (`opening_hours_schedule_ranges`).

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("opening_hours_schedule_ranges", |table| {
            table.id();
            table
                .foreign_id("schedule_id")
                .references("opening_hours_schedules")
                .cascade_on_delete();
            table.tiny_integer("weekday").unsigned();
            table.small_integer("start_minute").unsigned();
            // 1..1440; at or before the start means the range runs overnight.
            table.small_integer("end_minute").unsigned();
            table.small_integer("capacity").unsigned().nullable();
            table.string("label").length(191).nullable();
            table.jsonb("meta").nullable();
            table.small_integer("position").unsigned().default("0");
            table.timestamps();
            table
                .index(["schedule_id", "weekday"])
                .name("oh_schedule_ranges_schedule_weekday_idx");
        })
        .await
}
