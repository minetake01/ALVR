//! Laser beam + reticle visuals shared by every OpenXR front end (Quest client, PC test harness).

use crate::{LaserVisual, geometry::orientation_from_z_and_up, laser_beam_quad_pose};
use alvr_common::{Pose, glam::Vec3};

pub const RETICLE_TEX_SIZE: u32 = 64;
pub const BEAM_TEX_SIZE: u32 = 16;

/// A billboard quad (pose + width/height in meters) to submit as a composition layer.
#[derive(Clone, Copy, Debug)]
pub struct LaserQuad {
    pub pose: Pose,
    pub width: f32,
    pub height: f32,
}

/// Thin beam quad from the controller to the hit point, facing the viewer.
pub fn beam_quad(laser: &LaserVisual, viewer_pos: Vec3) -> Option<LaserQuad> {
    let (pose, length) = laser_beam_quad_pose(laser.origin, laser.target, viewer_pos)?;
    Some(LaserQuad {
        pose,
        width: 0.0018 + laser.press_t * 0.0009,
        height: length,
    })
}

/// Reticle quad sitting just in front of the hit point, fully billboarded toward the viewer in 3D;
/// contracts on press (12.5 mm -> 9.0 mm).
pub fn reticle_quad(laser: &LaserVisual, viewer_pos: Vec3) -> LaserQuad {
    let to_viewer = (viewer_pos - laser.target).normalize_or_zero();
    let orientation = orientation_from_z_and_up(to_viewer, Vec3::Y, Vec3::Z);
    let size = 0.0125 - laser.press_t * 0.0035;
    LaserQuad {
        pose: Pose {
            orientation,
            position: laser.target + to_viewer * 0.003,
        },
        width: size,
        height: size,
    }
}

pub fn beam_rgba() -> Vec<u8> {
    let size = BEAM_TEX_SIZE;
    let mut buf = vec![0u8; (size * size * 4) as usize];
    let center = (size as f32 - 1.0) * 0.5;
    for y in 0..size {
        for x in 0..size {
            let dx = ((x as f32 - center) / center.max(1.0)).abs();
            let alpha = (1.0 - dx * dx).clamp(0.0, 1.0);
            let off = ((y * size + x) * 4) as usize;
            // Optical Slate frost-white beam with subtle indigo tint
            buf[off] = 224;
            buf[off + 1] = 234;
            buf[off + 2] = 252;
            buf[off + 3] = (alpha * 205.0) as u8;
        }
    }
    buf
}

pub fn reticle_rgba() -> Vec<u8> {
    let size = RETICLE_TEX_SIZE;
    let mut buf = vec![0u8; (size * size * 4) as usize];
    let center = (size as f32 - 1.0) * 0.5;
    let outer_r = size as f32 * 0.42;
    let core_r = size as f32 * 0.28;

    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();
            let off = ((y * size + x) * 4) as usize;

            if dist <= core_r {
                buf[off] = 244;
                buf[off + 1] = 248;
                buf[off + 2] = 255;
                buf[off + 3] = 252;
            } else if dist <= outer_r {
                let edge_alpha = ((outer_r - dist) / (outer_r - core_r).max(1.0)).clamp(0.0, 1.0);
                buf[off] = 17;
                buf[off + 1] = 19;
                buf[off + 2] = 24;
                buf[off + 3] = (edge_alpha * 225.0) as u8;
            }
        }
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reticle_faces_viewer_in_full_3d_including_overhead_and_downward() {
        let viewer = Vec3::new(0.0, 1.6, 0.0);
        let targets = [
            Vec3::new(0.0, 1.6, -1.5),  // straight ahead
            Vec3::new(0.4, 1.1, -0.35), // looking down at wrist/keyboard
            Vec3::new(-0.5, 2.8, -0.4), // looking up at high panel
            Vec3::new(0.0, 3.0, 0.0),   // directly overhead (lying down)
            Vec3::new(0.0, 0.2, 0.0),   // directly below
        ];

        for target in targets {
            let laser = LaserVisual {
                origin: Vec3::new(0.2, 1.2, -0.2),
                target,
                press_t: 0.0,
            };
            let quad = reticle_quad(&laser, viewer);
            let normal = quad.pose.orientation * Vec3::Z;
            let expected = (viewer - target).normalize();
            assert!(
                quad.pose.orientation.is_normalized(),
                "reticle orientation must be normalized for target {target:?}"
            );
            assert!(
                normal.dot(expected) > 0.999,
                "reticle +Z ({normal:?}) should face viewer ({expected:?}) for target {target:?}"
            );
        }
    }
}
