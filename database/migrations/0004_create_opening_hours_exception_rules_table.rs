//! A calendar's exceptions: closed or custom hours on a date, a span or every year
//! (`opening_hours_exception_rules`).

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("opening_hours_exception_rules", |table| {
            table.id();
            table
                .foreign_id("calendar_id")
                .references("opening_hours_calendars")
                .cascade_on_delete();
            table.string("recurrence").length(16).default("none");
            // Yearly rules use the canonical leap year 2000; a yearly end may precede its start
            // (year wrap).
            table.date("starts_on");
            table.date("ends_on");
            table.string("label").length(191).nullable();
            table.small_integer("position").unsigned().default("0");
            table.jsonb("meta").nullable();
            table.timestamps();
            table.soft_deletes();
            table
                .index(["calendar_id", "starts_on"])
                .name("oh_exception_rules_calendar_start_idx");
            table.index(["recurrence", "ends_on"]).name("oh_exception_rules_prune_idx");
        })
        .await
}
