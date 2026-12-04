use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("clinics", |table| {
            table.id();
            table.string("name").default("clinic");
            table.string("timezone").nullable();
            table.timestamps();
            table.soft_deletes();
        })
        .await?;
    tx.schema()
        .create("plain_owners", |table| {
            table.id();
            table.timestamps();
        })
        .await?;
    tx.schema()
        .create("test_bookings", |table| {
            table.id();
            table.date_time("starts_at");
            table.date_time("ends_at").nullable();
            table.integer("duration_minutes").nullable();
            table.integer("seats").nullable();
            table.string("status").default("confirmed");
        })
        .await?;
    tx.schema()
        .create("appointments", |table| {
            table.id();
            table.date_time("starts_at");
            table.date_time("ends_at").nullable();
        })
        .await
}
