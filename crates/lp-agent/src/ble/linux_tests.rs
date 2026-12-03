use super::*;

#[test]
fn linux_ble_adapter_check_requires_powered_and_positive_central_role() {
    let central = vec!["central".to_owned()];
    let combo = vec!["central-peripheral".to_owned()];
    let periph_only = vec!["peripheral".to_owned()];
    let empty: Vec<String> = Vec::new();

    // Powered + positive central role -> enabled.
    assert!(adapter_supports_ble_central(Some(true), Some(&central)));
    assert!(adapter_supports_ble_central(Some(true), Some(&combo)));

    // Powered + peripheral-only or empty Roles -> disabled.
    assert!(!adapter_supports_ble_central(
        Some(true),
        Some(&periph_only)
    ));
    assert!(!adapter_supports_ble_central(Some(true), Some(&empty)));

    // Powered + missing Roles MUST fail closed (`false`); GattManager1 alone does NOT prove central.
    assert!(
        !adapter_supports_ble_central(Some(true), None),
        "missing Roles property must fail closed"
    );

    // Unpowered or unknown Powered -> always disabled.
    assert!(!adapter_supports_ble_central(Some(false), Some(&central)));
    assert!(!adapter_supports_ble_central(None, Some(&central)));
}

#[test]
fn linux_ble_find_powered_adapter_rejects_missing_roles_even_with_gatt_manager() {
    use zbus::names::OwnedInterfaceName;

    let mut objects: ManagedObjects = HashMap::new();
    let mut gatt_only_ifaces = HashMap::new();
    let mut adapter_props = HashMap::new();
    adapter_props.insert("Powered".to_owned(), OwnedVariant::from(true));
    gatt_only_ifaces.insert(
        OwnedInterfaceName::try_from("org.bluez.Adapter1").unwrap(),
        adapter_props,
    );
    gatt_only_ifaces.insert(
        OwnedInterfaceName::try_from("org.bluez.GattManager1").unwrap(),
        HashMap::new(),
    );
    gatt_only_ifaces.insert(
        OwnedInterfaceName::try_from("org.bluez.LEAdvertisingManager1").unwrap(),
        HashMap::new(),
    );
    objects.insert(
        OwnedObjectPath::try_from("/org/bluez/hci0").unwrap(),
        gatt_only_ifaces,
    );
    assert!(
        find_powered_adapter_path(&objects).is_none(),
        "GattManager1 / LEAdvertisingManager1 without positive central Roles must not qualify"
    );

    let mut central_props = HashMap::new();
    central_props.insert("Powered".to_owned(), OwnedVariant::from(true));
    central_props.insert(
        "Roles".to_owned(),
        Variant::from(vec!["central".to_owned()])
            .try_to_owned()
            .unwrap(),
    );
    let mut central_ifaces = HashMap::new();
    central_ifaces.insert(
        OwnedInterfaceName::try_from("org.bluez.Adapter1").unwrap(),
        central_props,
    );
    objects.insert(
        OwnedObjectPath::try_from("/org/bluez/hci1").unwrap(),
        central_ifaces,
    );
    let found = find_powered_adapter_path(&objects);
    assert_eq!(
        found.as_deref().map(|p| p.as_str()),
        Some("/org/bluez/hci1")
    );
}
