async fn start_daemon() -> Result<(), GfxError> {
    let config = supergfxctl::staging::load()?;
    let ctrl = CtrlGraphics::new(Arc::new(Mutex::new(config)))?;
    let connection = Connection::system().await?;
    let signal_context = SignalEmitter::new(&connection, DBUS_IFACE_PATH)?;
    start_notify_status(ctrl.dgpu_arc_clone(), signal_context).await?;
    connection.object_server().at(DBUS_IFACE_PATH, ctrl).await?;
    connection.request_name(DBUS_DEST_NAME).await?;
    std::future::pending().await
}
