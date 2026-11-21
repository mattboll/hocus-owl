use owl_bench::{Sandbox, connect};

#[tokio::test]
async fn the_guard_refuses_a_foreign_bus() {
    let refused = connect("unix:path=/run/user/1000/bus").await.unwrap_err();
    assert!(
        refused.to_string().contains("refusing the bus"),
        "{refused}"
    );
    if let Ok(session) = std::env::var("DBUS_SESSION_BUS_ADDRESS") {
        assert!(
            connect(&session).await.is_err(),
            "the session's bus was reached"
        );
    }

    let sandbox = Sandbox::new();
    let address = {
        let bus = sandbox.bus();
        let _connection = bus.connection().await;
        bus.address().to_owned()
    };
    // Once stopped, a private bus is no longer one of the test's.
    assert!(connect(&address).await.is_err());
}
