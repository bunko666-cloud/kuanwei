use kuanwei_core::model::LeadTimeItem;

#[test]
fn unknown_key_is_rejected_with_key_name() {
    let err = serde_json::from_str::<Vec<LeadTimeItem>>(r#"[{"item":"EV-PACK","lead_time":1}]"#)
        .expect_err("lead_time is not a field of LeadTimeItem");
    let msg = err.to_string();
    assert!(msg.contains("unknown field `lead_time`"), "{msg}");
    assert!(msg.contains("lead_time_periods"), "{msg}");
}

#[test]
fn known_keys_still_parse() {
    let v: Vec<LeadTimeItem> =
        serde_json::from_str(r#"[{"item":"EV-PACK","lead_time_periods":2,"order_type":"WO"}]"#).unwrap();
    assert_eq!(v[0].lead_time_periods, 2);
}
