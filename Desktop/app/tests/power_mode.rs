use glass_energy::monitor::State;
#[test]
fn small_battery_draw_during_grid_supply_is_not_house_backup_load(){
    let mut s=State::new(false);
    for(k,v)in[("grid_power",462.),("output_power",445.),("battery_average_power",-39.)]{s.values.insert(k.into(),v);}
    assert!(s.grid_supporting_home());assert_eq!(s.power_status(),"Питание от сети");
    assert_eq!(s.v("battery_average_power"),Some(-39.));
    s.values.insert("battery_average_power".into(),-500.);
    assert!(!s.grid_supporting_home());assert_eq!(s.power_status(),"Питает ваш дом");
}
#[test]
fn available_grid_voltage_does_not_hide_sbu_discharge(){
    let mut s=State::new(false);
    for(k,v)in[("grid_voltage",230.),("operating_mode",3.),("grid_power",0.),("output_power",445.),("battery_average_power",-500.)]{s.values.insert(k.into(),v);}
    assert!(!s.grid_supporting_home());
    s.values.insert("battery_average_power".into(),-39.);
    assert!(!s.grid_supporting_home());assert!(s.low_power_discharge());
    s.values.insert("operating_mode".into(),2.);assert!(s.grid_supporting_home());
}
