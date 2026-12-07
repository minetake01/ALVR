use alvr_common::{
    Pose,
    glam::{Quat, UVec2, Vec2, Vec3},
};
use alvr_overlay_protocol::{OverlayAnchor, OverlayShape};

#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub origin: Vec3,
    pub dir: Vec3,
}

impl Ray {
    /// Builds a forward ray from an OpenXR aim pose (forward is `-Z`).
    pub fn from_openxr_pose(pose: Pose) -> Self {
        Self {
            origin: pose.position,
            dir: (pose.orientation * Vec3::NEG_Z).normalize_or_zero(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitResult {
    pub distance: f32,
    /// Normalized screen UV: `(0, 0)` is top-left, `(1, 1)` is bottom-right.
    pub uv: Vec2,
    pub world_point: Vec3,
}

/// Computes `(width_meters, height_meters)` preserving source aspect ratio.
pub fn panel_size_meters(width_meters: f32, source_resolution: UVec2) -> Vec2 {
    let aspect = if source_resolution.x > 0 && source_resolution.y > 0 {
        source_resolution.y as f32 / source_resolution.x as f32
    } else {
        9.0 / 16.0
    };
    Vec2::new(width_meters.max(0.1), (width_meters * aspect).max(0.06))
}

/// Resolves a panel's screen-center pose in `STAGE` space (screen faces `+Z` in local space).
pub fn resolve_panel_world_pose(
    anchor: OverlayAnchor,
    local_pose: Pose,
    head_pose: Pose,
    left_wrist: Option<Pose>,
    right_wrist: Option<Pose>,
) -> Option<Pose> {
    let parent = match anchor {
        OverlayAnchor::World => return Some(local_pose),
        OverlayAnchor::Head => head_pose,
        OverlayAnchor::LeftWrist => left_wrist?,
        OverlayAnchor::RightWrist => right_wrist?,
    };

    Some(Pose {
        orientation: (parent.orientation * local_pose.orientation).normalize(),
        position: parent.position + parent.orientation * local_pose.position,
    })
}

/// Computes the OpenXR `XrCompositionLayerCylinderKHR` center pose from a screen-center pose.
///
/// OpenXR places the cylindrical arc centered around `-Z` at distance `radius` from the layer pose.
/// Shifting the layer pose forward along `+Z` by `radius` keeps the screen center stationary when
/// switching between `Quad` and `Cylinder`.
pub fn cylinder_layer_pose(screen_center_pose: Pose, radius: f32) -> Pose {
    Pose {
        orientation: screen_center_pose.orientation,
        position: screen_center_pose.position
            + screen_center_pose.orientation * Vec3::new(0.0, 0.0, radius),
    }
}

/// Computes the central angle (radians) of a cylindrical overlay layer.
pub fn cylinder_central_angle(width_meters: f32, radius: f32) -> f32 {
    (width_meters / radius.max(0.25)).clamp(0.05, std::f32::consts::PI * 1.5)
}

/// Intersects `ray` with a flat quad centered at `panel_pose` (local XY plane, facing `+Z`).
pub fn intersect_ray_quad(ray: Ray, panel_pose: Pose, size_meters: Vec2) -> Option<HitResult> {
    let inv_rot = panel_pose.orientation.inverse();
    let local_origin = inv_rot * (ray.origin - panel_pose.position);
    let local_dir = inv_rot * ray.dir;

    // Require ray to approach the front face (moving toward -Z) or non-parallel.
    if local_dir.z.abs() < 1e-5 {
        return None;
    }

    let t = -local_origin.z / local_dir.z;
    if t <= 0.02 || t > 15.0 {
        return None;
    }

    let hit_local = local_origin + local_dir * t;
    let half_w = size_meters.x * 0.5;
    let half_h = size_meters.y * 0.5;

    if hit_local.x.abs() > half_w || hit_local.y.abs() > half_h {
        return None;
    }

    let u = (hit_local.x / size_meters.x) + 0.5;
    let v = 0.5 - (hit_local.y / size_meters.y);

    Some(HitResult {
        distance: t,
        uv: Vec2::new(u.clamp(0.0, 1.0), v.clamp(0.0, 1.0)),
        world_point: ray.origin + ray.dir * t,
    })
}

/// Intersects `ray` with the interior of an OpenXR cylindrical overlay matching `cylinder_layer_pose`.
pub fn intersect_ray_cylinder(
    ray: Ray,
    screen_center_pose: Pose,
    size_meters: Vec2,
    radius: f32,
) -> Option<HitResult> {
    let radius = radius.max(0.25);
    let cyl_pose = cylinder_layer_pose(screen_center_pose, radius);
    let inv_rot = cyl_pose.orientation.inverse();
    let o = inv_rot * (ray.origin - cyl_pose.position);
    let d = inv_rot * ray.dir;

    // Solve (o.x + t*d.x)^2 + (o.z + t*d.z)^2 = r^2
    let a = d.x * d.x + d.z * d.z;
    if a < 1e-7 {
        return None;
    }
    let b = 2.0 * (o.x * d.x + o.z * d.z);
    let c = o.x * o.x + o.z * o.z - radius * radius;
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 {
        return None;
    }

    let sqrt_disc = disc.sqrt();
    let t_candidates = [(-b - sqrt_disc) / (2.0 * a), (-b + sqrt_disc) / (2.0 * a)];

    let half_angle = cylinder_central_angle(size_meters.x, radius) * 0.5;
    let half_h = size_meters.y * 0.5;

    let mut best: Option<HitResult> = None;
    for t in t_candidates {
        if t <= 0.02 || t > 15.0 {
            continue;
        }
        let hit_local = o + d * t;
        if hit_local.y.abs() > half_h {
            continue;
        }
        // Angle measured from -Z toward +X: theta = atan2(x, -z)
        let theta = hit_local.x.atan2(-hit_local.z);
        if theta.abs() > half_angle {
            continue;
        }

        let u = (theta / (2.0 * half_angle)) + 0.5;
        let v = 0.5 - (hit_local.y / size_meters.y);
        let candidate = HitResult {
            distance: t,
            uv: Vec2::new(u.clamp(0.0, 1.0), v.clamp(0.0, 1.0)),
            world_point: ray.origin + ray.dir * t,
        };
        if best.is_none_or(|b| candidate.distance < b.distance) {
            best = Some(candidate);
        }
    }

    best
}

pub fn intersect_ray_panel(
    ray: Ray,
    screen_center_pose: Pose,
    size_meters: Vec2,
    shape: OverlayShape,
    supports_cylinder: bool,
) -> Option<HitResult> {
    match shape {
        OverlayShape::Cylinder { radius } if supports_cylinder => {
            intersect_ray_cylinder(ray, screen_center_pose, size_meters, radius)
        }
        _ => intersect_ray_quad(ray, screen_center_pose, size_meters),
    }
}

/// Computes a comfortable initial world pose directly in front of the user's head, level to horizon.
pub fn spawn_pose_in_front_of_head(head_pose: Pose, distance_meters: f32) -> Pose {
    let forward = head_pose.orientation * Vec3::NEG_Z;
    let mut flat_forward = Vec3::new(forward.x, 0.0, forward.z);
    if flat_forward.length_squared() < 1e-4 {
        flat_forward = Vec3::NEG_Z;
    } else {
        flat_forward = flat_forward.normalize();
    }
    // Screen front face is +Z, so orient +Z back toward the viewer (-flat_forward).
    let yaw = (-flat_forward.x).atan2(-flat_forward.z);
    Pose {
        orientation: Quat::from_rotation_y(yaw),
        position: head_pose.position + flat_forward * distance_meters + Vec3::new(0.0, -0.05, 0.0),
    }
}

/// Computes a horizon-leveled (roll-free) orientation facing `viewer_pos` from `panel_pos`,
/// giving smooth window placement without accidental sideways tilt.
pub fn face_viewer_horizon_level(panel_pos: Vec3, viewer_pos: Vec3) -> Quat {
    let to_viewer = viewer_pos - panel_pos;
    let horiz_len = to_viewer.x.hypot(to_viewer.z);
    if horiz_len < 1e-4 {
        return Quat::IDENTITY;
    }
    let yaw = to_viewer.x.atan2(to_viewer.z);
    let pitch = (-to_viewer.y).atan2(horiz_len).clamp(-0.65, 0.65);
    (Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch)).normalize()
}

/// Computes pose + length for a thin billboarded `XrCompositionLayerQuad` laser beam stretching
/// from `origin` to `target` with its front face (+Z) rotated toward `viewer_pos`.
pub fn laser_beam_quad_pose(origin: Vec3, target: Vec3, viewer_pos: Vec3) -> Option<(Pose, f32)> {
    let delta = target - origin;
    let length = delta.length();
    if length < 0.02 {
        return None;
    }
    let midpoint = (origin + target) * 0.5;
    // Quad height (+Y) aligns along the beam axis; +Z faces the viewer around the beam axis.
    let y_axis = delta / length;
    let to_viewer = (viewer_pos - midpoint).normalize_or_zero();
    let mut x_axis = y_axis.cross(to_viewer);
    if x_axis.length_squared() < 1e-5 {
        x_axis = y_axis.cross(Vec3::X);
        if x_axis.length_squared() < 1e-5 {
            x_axis = y_axis.cross(Vec3::Z);
        }
    }
    let x_axis = x_axis.normalize();
    let z_axis = x_axis.cross(y_axis).normalize();
    let rot = Quat::from_mat3(&alvr_common::glam::Mat3::from_cols(x_axis, y_axis, z_axis));
    Some((
        Pose {
            orientation: rot.normalize(),
            position: midpoint,
        },
        length,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ray_hits_quad_center_and_corners() {
        let panel = Pose {
            orientation: Quat::IDENTITY,
            position: Vec3::new(0.0, 1.5, -1.5),
        };
        let size = Vec2::new(1.6, 0.9);

        // Straight ahead from origin at y=1.5 hits exact center (0.5, 0.5)
        let center_ray = Ray {
            origin: Vec3::new(0.0, 1.5, 0.0),
            dir: Vec3::NEG_Z,
        };
        let hit = intersect_ray_quad(center_ray, panel, size).unwrap();
        assert!((hit.distance - 1.5).abs() < 1e-4);
        assert!((hit.uv.x - 0.5).abs() < 1e-4);
        assert!((hit.uv.y - 0.5).abs() < 1e-4);

        // Top-left corner: x = -0.8, y = 1.5 + 0.45 = 1.95 -> uv = (0, 0)
        let tl_ray = Ray {
            origin: Vec3::new(0.0, 1.5, 0.0),
            dir: (Vec3::new(-0.79, 0.44, -1.5)).normalize(),
        };
        let tl_hit = intersect_ray_quad(tl_ray, panel, size).unwrap();
        assert!(tl_hit.uv.x < 0.02);
        assert!(tl_hit.uv.y < 0.02);

        // Miss outside bounds
        let miss_ray = Ray {
            origin: Vec3::new(0.0, 1.5, 0.0),
            dir: Vec3::new(2.0, 0.0, -1.5).normalize(),
        };
        assert!(intersect_ray_quad(miss_ray, panel, size).is_none());
    }

    #[test]
    fn ray_hits_cylinder_interior_preserving_center_and_uv() {
        let panel = Pose {
            orientation: Quat::IDENTITY,
            position: Vec3::new(0.0, 1.5, -1.5),
        };
        let size = Vec2::new(1.6, 0.9);
        let radius = 1.5;

        // Center ray hits exact screen center at z = -1.5
        let center_ray = Ray {
            origin: Vec3::new(0.0, 1.5, 0.0),
            dir: Vec3::NEG_Z,
        };
        let hit = intersect_ray_cylinder(center_ray, panel, size, radius).unwrap();
        assert!((hit.distance - 1.5).abs() < 1e-3);
        assert!((hit.uv.x - 0.5).abs() < 1e-3);
        assert!((hit.uv.y - 0.5).abs() < 1e-3);

        // Right-side ray hits u > 0.5
        let right_ray = Ray {
            origin: Vec3::new(0.0, 1.5, 0.0),
            dir: Vec3::new(0.4, 0.0, -1.0).normalize(),
        };
        let right_hit = intersect_ray_cylinder(right_ray, panel, size, radius).unwrap();
        assert!(right_hit.uv.x > 0.7 && right_hit.uv.x < 1.0);
        assert!((right_hit.uv.y - 0.5).abs() < 1e-3);
    }
}
