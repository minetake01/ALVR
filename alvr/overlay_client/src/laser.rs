//! Laser beam + reticle visuals shared by every OpenXR front end (Quest client, PC test harness).

use crate::{LaserVisual, laser_beam_quad_pose};
use alvr_common::{
    Pose,
    glam::{Quat, Vec3},
};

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

/// Reticle quad sitting just in front of the hit point; contracts on press (12.5 mm -> 9.0 mm).
pub fn reticle_quad(laser: &LaserVisual, viewer_pos: Vec3) -> LaserQuad {
    let to_viewer = (viewer_pos - laser.target).normalize_or_zero();
    let yaw = to_viewer.x.atan2(to_viewer.z);
    let size = 0.0125 - laser.press_t * 0.0035;
    LaserQuad {
        pose: Pose {
            orientation: Quat::from_rotation_y(yaw),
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
