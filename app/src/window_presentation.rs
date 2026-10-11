use std::process::Command;

pub fn dispatch_float(address: &str, enabled: bool) -> String {
    let action = if enabled { "on" } else { "off" };
    format!("hl.dsp.window.float({{ action = \"{action}\", window = \"address:{address}\" }})")
}

pub fn dispatch_move(address: &str, x: i32, y: i32) -> String {
    format!(
        "hl.dsp.window.move({{ x = {x}, y = {y}, relative = false, window = \"address:{address}\" }})"
    )
}

pub fn bar_toggle_state(mode: &str, visible: bool, restore_floating: bool) -> (&'static str, bool) {
    if mode == "native" || (mode == "normal" && restore_floating) {
        ("anchored", true)
    } else {
        (
            if mode == "anchored" {
                "anchored"
            } else {
                "normal"
            },
            !visible,
        )
    }
}

pub fn window_address_for_pid(clients_json: &str, pid: u32) -> Option<String> {
    let clients: serde_json::Value = serde_json::from_str(clients_json).ok()?;
    clients.as_array()?.iter().find_map(|client| {
        let client_pid = client.get("pid")?.as_u64()?;
        let address = client.get("address")?.as_str()?;
        (client_pid == u64::from(pid) && valid_address(address)).then(|| address.to_owned())
    })
}

pub fn clamp_window_origin(
    monitors_json: &str,
    x: i32,
    y: i32,
    window_width: i32,
    window_height: i32,
) -> Option<(i32, i32)> {
    let monitors: serde_json::Value = serde_json::from_str(monitors_json).ok()?;
    let monitors = monitors.as_array()?;
    let monitor = monitors
        .iter()
        .find(|monitor| {
            let scale = monitor
                .get("scale")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(1.0);
            let width = monitor
                .get("width")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0)
                / scale;
            let height = monitor
                .get("height")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0)
                / scale;
            let monitor_x = monitor
                .get("x")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0) as f64;
            let monitor_y = monitor
                .get("y")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0) as f64;
            let center_x = f64::from(x) + f64::from(window_width) / 2.0;
            let center_y = f64::from(y) + f64::from(window_height) / 2.0;
            center_x >= monitor_x
                && center_x <= monitor_x + width
                && center_y >= monitor_y
                && center_y <= monitor_y + height
        })
        .or_else(|| monitors.iter().find(|monitor| monitor["focused"] == true))?;

    let scale = monitor
        .get("scale")
        .and_then(serde_json::Value::as_f64)
        .unwrap_or(1.0);
    let logical_width = (monitor.get("width")?.as_f64()? / scale).floor() as i32;
    let logical_height = (monitor.get("height")?.as_f64()? / scale).floor() as i32;
    let monitor_x = monitor.get("x")?.as_i64()? as i32;
    let monitor_y = monitor.get("y")?.as_i64()? as i32;
    let reserved = monitor
        .get("reserved")
        .and_then(serde_json::Value::as_array);
    let reserved_at = |index| {
        reserved
            .and_then(|values| values.get(index))
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(0) as i32
    };
    let min_x = monitor_x + reserved_at(0);
    let min_y = monitor_y + reserved_at(1);
    let max_x = (monitor_x + logical_width - reserved_at(2) - window_width).max(min_x);
    let max_y = (monitor_y + logical_height - reserved_at(3) - window_height).max(min_y);
    Some((x.clamp(min_x, max_x), y.clamp(min_y, max_y)))
}

pub fn fit_window_size(
    monitors_json: &str,
    x: i32,
    y: i32,
    preferred_width: i32,
    preferred_height: i32,
    min_width: i32,
    min_height: i32,
) -> Option<(i32, i32)> {
    let monitors: serde_json::Value = serde_json::from_str(monitors_json).ok()?;
    let monitors = monitors.as_array()?;
    let monitor = monitors
        .iter()
        .find(|monitor| {
            let scale = monitor
                .get("scale")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(1.0);
            let width = monitor
                .get("width")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0)
                / scale;
            let height = monitor
                .get("height")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0)
                / scale;
            let monitor_x = monitor
                .get("x")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0) as f64;
            let monitor_y = monitor
                .get("y")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0) as f64;
            f64::from(x) >= monitor_x
                && f64::from(x) <= monitor_x + width
                && f64::from(y) >= monitor_y
                && f64::from(y) <= monitor_y + height
        })
        .or_else(|| monitors.iter().find(|monitor| monitor["focused"] == true))?;
    let scale = monitor
        .get("scale")
        .and_then(serde_json::Value::as_f64)
        .unwrap_or(1.0);
    let reserved = monitor
        .get("reserved")
        .and_then(serde_json::Value::as_array);
    let reserved_at = |index| {
        reserved
            .and_then(|values| values.get(index))
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(0) as i32
    };
    let available_width =
        (monitor.get("width")?.as_f64()? / scale).floor() as i32 - reserved_at(0) - reserved_at(2);
    let available_height =
        (monitor.get("height")?.as_f64()? / scale).floor() as i32 - reserved_at(1) - reserved_at(3);
    Some((
        preferred_width
            .min(available_width)
            .max(min_width.min(available_width)),
        preferred_height
            .min(available_height)
            .max(min_height.min(available_height)),
    ))
}

pub fn dispatch_resize(address: &str, width: i32, height: i32) -> String {
    format!(
        "hl.dsp.window.resize({{ x = {width}, y = {height}, relative = false, window = \"address:{address}\" }})"
    )
}

pub fn initial_window_rule_script(enabled: bool) -> &'static str {
    if enabled {
        "if omarchy_owui_initial_float_rule == nil then omarchy_owui_initial_float_rule = hl.window_rule({ name = \"omarchy-owui-initial-float\", match = { initial_title = \"^Omarchy Chat$\" }, float = true, size = { 940, 680 } }) end; omarchy_owui_initial_float_rule:set_enabled(true)"
    } else {
        "if omarchy_owui_initial_float_rule ~= nil then omarchy_owui_initial_float_rule:set_enabled(false) end"
    }
}

pub fn set_initial_window_float_rule(enabled: bool) -> Result<(), String> {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return Ok(());
    }
    let output = Command::new("hyprctl")
        .args(["eval", initial_window_rule_script(enabled)])
        .output()
        .map_err(|_| "Hyprland could not configure the initial chat window rule".to_owned())?;
    if !output.status.success() {
        return Err("Hyprland could not configure the initial chat window rule".to_owned());
    }
    Ok(())
}

fn valid_address(address: &str) -> bool {
    let Some(hex) = address.strip_prefix("0x") else {
        return false;
    };
    !hex.is_empty() && hex.chars().all(|character| character.is_ascii_hexdigit())
}

pub fn apply_hyprland_mode(
    pid: u32,
    floating: bool,
    anchor: Option<(i32, i32)>,
) -> Result<(), String> {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return Ok(());
    }

    let clients = Command::new("hyprctl")
        .args(["-j", "clients"])
        .output()
        .map_err(|_| "Hyprland window control is unavailable".to_owned())?;
    if !clients.status.success() {
        return Err("Hyprland could not list application windows".to_owned());
    }
    let address = window_address_for_pid(&String::from_utf8_lossy(&clients.stdout), pid)
        .ok_or_else(|| "Could not locate the Omarchy Chat window in Hyprland".to_owned())?;
    let initial_rule_disable = set_initial_window_float_rule(false);

    let float_result = Command::new("hyprctl")
        .args(["dispatch", &dispatch_float(&address, floating)])
        .output()
        .map_err(|_| "Hyprland could not change the chat window layout".to_owned())?;
    if !float_result.status.success() {
        return Err("Hyprland could not change the chat window layout".to_owned());
    }

    if floating {
        if let Some((x, y)) = anchor {
            let monitors = Command::new("hyprctl")
                .args(["-j", "monitors"])
                .output()
                .map_err(|_| "Hyprland could not read monitor geometry".to_owned())?;
            if !monitors.status.success() {
                return Err("Hyprland could not read monitor geometry".to_owned());
            }
            let monitors_json = String::from_utf8_lossy(&monitors.stdout);
            let (width, height) = fit_window_size(&monitors_json, x, y, 940, 680, 480, 360)
                .ok_or_else(|| {
                    "Could not determine the monitor for the floating chat window".to_owned()
                })?;
            let resize_result = Command::new("hyprctl")
                .args(["dispatch", &dispatch_resize(&address, width, height)])
                .output()
                .map_err(|_| "Hyprland could not resize the chat window".to_owned())?;
            if !resize_result.status.success() {
                return Err("Hyprland could not resize the chat window".to_owned());
            }
            let (x, y) =
                clamp_window_origin(&monitors_json, x, y, width, height).ok_or_else(|| {
                    "Could not determine the monitor for the floating chat window".to_owned()
                })?;
            let move_result = Command::new("hyprctl")
                .args(["dispatch", &dispatch_move(&address, x, y)])
                .output()
                .map_err(|_| "Hyprland could not place the chat window near the bar".to_owned())?;
            if !move_result.status.success() {
                return Err("Hyprland could not place the chat window near the bar".to_owned());
            }
        }
    }
    initial_rule_disable?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        bar_toggle_state, clamp_window_origin, dispatch_float, dispatch_move, dispatch_resize,
        fit_window_size, initial_window_rule_script, window_address_for_pid,
    };

    #[test]
    fn float_dispatch_targets_the_exact_window_and_requested_mode() {
        assert_eq!(
            dispatch_float("0xabc", true),
            "hl.dsp.window.float({ action = \"on\", window = \"address:0xabc\" })"
        );
        assert_eq!(
            dispatch_float("0xabc", false),
            "hl.dsp.window.float({ action = \"off\", window = \"address:0xabc\" })"
        );
    }

    #[test]
    fn move_dispatch_uses_absolute_icon_anchor_coordinates() {
        assert_eq!(
            dispatch_move("0xabc", 1240, 42),
            "hl.dsp.window.move({ x = 1240, y = 42, relative = false, window = \"address:0xabc\" })"
        );
    }

    #[test]
    fn resize_dispatch_uses_exact_fitted_dimensions() {
        assert_eq!(
            dispatch_resize("0xabc", 940, 526),
            "hl.dsp.window.resize({ x = 940, y = 526, relative = false, window = \"address:0xabc\" })"
        );
    }

    #[test]
    fn initial_float_rule_is_named_scoped_and_can_be_armed_or_disarmed() {
        assert!(initial_window_rule_script(true).contains("initial_title = \"^Omarchy Chat$\""));
        assert!(initial_window_rule_script(true).contains("float = true, size = { 940, 680 }"));
        assert!(initial_window_rule_script(true).ends_with("set_enabled(true)"));
        assert!(initial_window_rule_script(false).contains("set_enabled(false)"));
    }

    #[test]
    fn window_lookup_requires_the_app_process_id_and_valid_address() {
        let clients = r#"[
            {"pid":11,"address":"0xaaa"},
            {"pid":42,"address":"0xabc"},
            {"pid":42,"address":"invalid"}
        ]"#;
        assert_eq!(
            window_address_for_pid(clients, 42),
            Some("0xabc".to_owned())
        );
        assert_eq!(window_address_for_pid(clients, 9), None);
    }

    #[test]
    fn floating_window_position_is_clamped_to_scaled_monitor_work_area() {
        let monitors = r#"[{"x":960,"y":-60,"width":3440,"height":1440,
            "scale":1.6,"reserved":[0,26,0,0],"focused":true}]"#;
        assert_eq!(
            clamp_window_origin(monitors, 3000, 900, 940, 680),
            Some((2170, 160))
        );
    }

    #[test]
    fn anchored_window_size_fits_small_scaled_monitor_work_area() {
        let monitors = r#"[{"x":0,"y":0,"width":1280,"height":720,
            "scale":1.25,"reserved":[0,30,0,20],"focused":true}]"#;
        assert_eq!(
            fit_window_size(monitors, 20, 20, 940, 680, 480, 360),
            Some((940, 526))
        );
    }

    #[test]
    fn bar_click_preserves_popout_by_default_and_can_restore_anchor() {
        assert_eq!(bar_toggle_state("native", true, false), ("anchored", true));
        assert_eq!(
            bar_toggle_state("anchored", true, false),
            ("anchored", false)
        );
        assert_eq!(bar_toggle_state("normal", false, false), ("normal", true));
        assert_eq!(bar_toggle_state("normal", false, true), ("anchored", true));
    }
}
