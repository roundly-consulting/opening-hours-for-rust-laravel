//! A calendar's weekly schedules, the base one and windowed ones (`opening_hours_schedules`).

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("opening_hours_schedules", |table| {
            table.id();
            table
                .foreign_id("calendar_id")
                .references("opening_hours_calendars")
                .cascade_on_delete();
            table.string("label").length(191).nullable();
            table.small_integer("priority").default("0");
            table.string("recurrence").length(16).default("none");
            // Yearly windows are stored in the canonical leap year 2000; the year is never read.
            table.date("effective_from").nullable();
            table.date("effective_until").nullable();
            table.small_integer("position").unsigned().default("0");
            table.jsonb("meta").nullable();
            table.timestamps();
            table.soft_deletes();
            table
                .index(["calendar_id", "priority"])
                .name("oh_schedules_calendar_priority_idx");
        })
        .await
}
