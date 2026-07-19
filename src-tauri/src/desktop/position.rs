use crate::settings::SavedWindowPosition;

const FALLBACK_MARGIN_LOGICAL: f64 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhysicalPoint {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhysicalSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhysicalRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MonitorGeometry {
    pub name: String,
    pub scale_factor: f64,
    pub work_area: PhysicalRect,
    pub primary: bool,
}

pub fn point(x: i32, y: i32) -> PhysicalPoint {
    PhysicalPoint { x, y }
}

pub fn size(width: u32, height: u32) -> PhysicalSize {
    PhysicalSize { width, height }
}

pub fn rect(x: i32, y: i32, width: u32, height: u32) -> PhysicalRect {
    PhysicalRect {
        x,
        y,
        width,
        height,
    }
}

pub fn monitor(
    name: &str,
    scale_factor: f64,
    work_area: PhysicalRect,
    primary: bool,
) -> MonitorGeometry {
    MonitorGeometry {
        name: name.to_owned(),
        scale_factor,
        work_area,
        primary,
    }
}

pub fn logical_offset_from_physical(
    position: PhysicalPoint,
    monitor: &MonitorGeometry,
) -> SavedWindowPosition {
    let scale = safe_scale(monitor.scale_factor);
    SavedWindowPosition {
        monitor_name: monitor.name.clone(),
        x: f64::from(position.x - monitor.work_area.x) / scale,
        y: f64::from(position.y - monitor.work_area.y) / scale,
    }
}

pub fn restore_physical_position(
    saved: &SavedWindowPosition,
    monitors: &[MonitorGeometry],
    window_size: PhysicalSize,
) -> Option<PhysicalPoint> {
    let named = monitors
        .iter()
        .find(|monitor| monitor.name == saved.monitor_name);
    let target = named.or_else(|| monitors.iter().find(|monitor| monitor.primary))?;
    let scale = safe_scale(target.scale_factor);
    let desired = if named.is_some() {
        point(
            target.work_area.x + (saved.x * scale).round() as i32,
            target.work_area.y + (saved.y * scale).round() as i32,
        )
    } else {
        let margin = (FALLBACK_MARGIN_LOGICAL * scale).round() as i32;
        point(
            target.work_area.x + target.work_area.width as i32 - window_size.width as i32 - margin,
            target.work_area.y + margin,
        )
    };
    Some(clamp_to_work_area(desired, window_size, target.work_area))
}

fn safe_scale(scale_factor: f64) -> f64 {
    if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    }
}

fn clamp_to_work_area(
    position: PhysicalPoint,
    window_size: PhysicalSize,
    work_area: PhysicalRect,
) -> PhysicalPoint {
    let max_x = work_area
        .x
        .max(work_area.x + work_area.width as i32 - window_size.width as i32);
    let max_y = work_area
        .y
        .max(work_area.y + work_area.height as i32 - window_size.height as i32);
    point(
        position.x.clamp(work_area.x, max_x),
        position.y.clamp(work_area.y, max_y),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::SavedWindowPosition;

    #[test]
    fn restores_relative_logical_offset_on_a_scaled_named_monitor() {
        let saved = SavedWindowPosition {
            monitor_name: "DISPLAY2".into(),
            x: 100.0,
            y: 40.0,
        };
        let monitor = monitor("DISPLAY2", 1.5, rect(1920, 0, 2560, 1440), false);

        assert_eq!(
            restore_physical_position(&saved, &[monitor], size(342, 51)),
            Some(point(2070, 60))
        );
    }

    #[test]
    fn missing_monitor_falls_back_to_primary_top_right_with_margin() {
        let saved = SavedWindowPosition {
            monitor_name: "REMOVED".into(),
            x: 10.0,
            y: 10.0,
        };
        let primary = monitor("DISPLAY1", 1.25, rect(0, 0, 1920, 1040), true);

        assert_eq!(
            restore_physical_position(&saved, &[primary], size(285, 43)),
            Some(point(1615, 20))
        );
    }

    #[test]
    fn saves_monitor_relative_logical_offsets_with_negative_work_area_origin() {
        let monitor = monitor("DISPLAY3", 2.0, rect(-1600, -200, 1600, 900), false);

        assert_eq!(
            logical_offset_from_physical(point(-1400, -100), &monitor),
            SavedWindowPosition {
                monitor_name: "DISPLAY3".into(),
                x: 100.0,
                y: 50.0,
            }
        );
    }

    #[test]
    fn clamps_the_entire_window_inside_the_named_monitor_work_area() {
        let saved = SavedWindowPosition {
            monitor_name: "DISPLAY2".into(),
            x: 2000.0,
            y: -50.0,
        };
        let monitor = monitor("DISPLAY2", 1.5, rect(1920, 40, 1920, 1040), false);

        assert_eq!(
            restore_physical_position(&saved, &[monitor], size(450, 570)),
            Some(point(3390, 40))
        );
    }

    #[test]
    fn missing_named_monitor_without_a_primary_keeps_the_tauri_default_position() {
        let saved = SavedWindowPosition {
            monitor_name: "REMOVED".into(),
            x: 10.0,
            y: 10.0,
        };
        let available = monitor("DISPLAY2", 1.0, rect(1920, 0, 1920, 1080), false);

        assert_eq!(
            restore_physical_position(&saved, &[available], size(228, 34)),
            None
        );
    }
}
