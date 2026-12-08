mod audio;

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use audio::AudioEngine;
use macroquad::prelude::*;

const WORLD_W: f32 = 960.0;
const WORLD_H: f32 = 540.0;
const HUD_H: f32 = 34.0;
const SLICE_W: f32 = 8.0;

const GRAVITY: f32 = 540.0;
const THRUST: f32 = 1120.0;
const MAX_FALL_SPEED: f32 = 300.0;
const MAX_CLIMB_SPEED: f32 = -270.0;
const BASE_SCROLL_SPEED: f32 = 320.0;
const MAX_SCROLL_SPEED: f32 = 680.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum GameState {
    Ready,
    Playing,
    GameOver,
}

#[derive(Clone, Copy)]
struct Slice {
    ceil: f32,
    floor: f32,
    obstacle: Option<(f32, f32)>,
}

struct Smoke {
    x: f32,
    y: f32,
    size: f32,
    age: f32,
}

struct Rng(u64);

impl Rng {
    fn from_time() -> Self {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9e37_79b9_7f4a_7c15);
        Self(seed | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / ((1u32 << 24) as f32)
    }

    fn range(&mut self, min: f32, max: f32) -> f32 {
        min + (max - min) * self.f32()
    }
}

struct Game {
    state: GameState,
    copter_x: f32,
    copter_y: f32,
    copter_vy: f32,
    thrust_blend: f32,
    scroll_accum: f32,
    distance: f32,
    best_score: u64,
    slices: VecDeque<Slice>,
    slices_since_obstacle: usize,
    active_obstacle: Option<(f32, f32, usize)>,
    ceil_vel: f32,
    floor_vel: f32,
    smoke: Vec<Smoke>,
    smoke_timer: f32,
    rotor_tick: f32,
    rng: Rng,
}

impl Game {
    fn new(best_score: u64) -> Self {
        let mut game = Self {
            state: GameState::Ready,
            copter_x: 190.0,
            copter_y: WORLD_H * 0.5,
            copter_vy: 0.0,
            thrust_blend: 0.0,
            scroll_accum: 0.0,
            distance: 0.0,
            best_score,
            slices: VecDeque::new(),
            slices_since_obstacle: 0,
            active_obstacle: None,
            ceil_vel: 0.0,
            floor_vel: 0.0,
            smoke: Vec::new(),
            smoke_timer: 0.0,
            rotor_tick: 0.0,
            rng: Rng::from_time(),
        };
        game.reset();
        game
    }

    fn reset(&mut self) {
        self.state = GameState::Ready;
        self.copter_y = HUD_H + (WORLD_H - HUD_H) * 0.5;
        self.copter_vy = 0.0;
        self.thrust_blend = 0.0;
        self.scroll_accum = 0.0;
        self.distance = 0.0;
        self.slices_since_obstacle = 0;
        self.active_obstacle = None;
        self.ceil_vel = 0.0;
        self.floor_vel = 0.0;
        self.smoke.clear();
        self.slices.clear();

        let count = (WORLD_W / SLICE_W).ceil() as usize + 2;
        let init_ceil = HUD_H + 55.0;
        let init_floor = WORLD_H - 55.0;
        for _ in 0..count {
            self.slices.push_back(Slice {
                ceil: init_ceil,
                floor: init_floor,
                obstacle: None,
            });
        }
    }

    fn score(&self) -> u64 {
        (self.distance / 4.0) as u64
    }

    fn next_slice(&mut self) -> Slice {
        let prev = *self.slices.back().unwrap_or(&Slice {
            ceil: HUD_H + 55.0,
            floor: WORLD_H - 55.0,
            obstacle: None,
        });

        let play_h = WORLD_H - HUD_H;
        let difficulty = (self.score() as f32 / 1600.0).min(1.0);
        let min_gap = (play_h * (0.56 - 0.22 * difficulty)).max(130.0);

        self.ceil_vel = (self.ceil_vel * 0.78 + self.rng.range(-6.0, 6.0)).clamp(-12.0, 12.0);
        self.floor_vel = (self.floor_vel * 0.78 + self.rng.range(-6.0, 6.0)).clamp(-12.0, 12.0);

        let mut ceil = (prev.ceil + self.ceil_vel).clamp(HUD_H + 16.0, WORLD_H - min_gap - 16.0);
        let mut floor = (prev.floor + self.floor_vel).clamp(ceil + min_gap, WORLD_H - 16.0);

        if floor - ceil < min_gap {
            let mid = (ceil + floor) * 0.5;
            ceil = (mid - min_gap * 0.5).max(HUD_H + 16.0);
            floor = (mid + min_gap * 0.5).min(WORLD_H - 16.0);
        }

        if let Some((top, bot, rem)) = self.active_obstacle.take() {
            if rem > 1 {
                self.active_obstacle = Some((top, bot, rem - 1));
            }
            let clamped_top = top.max(ceil + 6.0);
            let clamped_bot = bot.min(floor - 6.0);
            let obstacle = if clamped_bot - clamped_top >= 14.0 {
                Some((clamped_top, clamped_bot))
            } else {
                None
            };
            return Slice {
                ceil,
                floor,
                obstacle,
            };
        }

        self.slices_since_obstacle += 1;
        let spawn_interval = (90.0 - 52.0 * difficulty) as usize;
        let spawn_chance = 0.10 + 0.12 * difficulty;
        let obstacle =
            if self.slices_since_obstacle >= spawn_interval && self.rng.f32() < spawn_chance {
                self.slices_since_obstacle = 0;
                let gap = floor - ceil;
                let height_frac = 0.20 + 0.30 * difficulty;
            let min_clearance = 78.0;
            let max_obs_h = (gap - min_clearance).max(0.0);
            let obs_h = (gap * height_frac).clamp(40.0, 190.0).min(max_obs_h);
            let margin = 16.0;
            if gap > obs_h + margin * 2.0 && obs_h >= 24.0 {
                let top = self.rng.range(ceil + margin, floor - obs_h - margin);
                let bot = top + obs_h;
                let width_slices = 5 + (self.rng.next_u64() % 4) as usize; // 40..64px wide bricks
                self.active_obstacle = Some((top, bot, width_slices - 1));
                Some((top, bot))
            } else {
                None
            }
        } else {
            None
        };

        Slice {
            ceil,
            floor,
            obstacle,
        }
    }

    fn update(&mut self, dt: f32, thrusting: bool) -> bool {
        self.rotor_tick += dt * if thrusting { 24.0 } else { 15.0 };
        if self.state != GameState::Playing {
            return false;
        }

        let target_blend = if thrusting { 1.0 } else { 0.0 };
        let blend_rate = (10.0 * dt).min(1.0);
        self.thrust_blend += (target_blend - self.thrust_blend) * blend_rate;

        let net_accel = GRAVITY - THRUST * self.thrust_blend;
        self.copter_vy = (self.copter_vy + net_accel * dt).clamp(MAX_CLIMB_SPEED, MAX_FALL_SPEED);
        self.copter_y += self.copter_vy * dt;

        let scroll_speed =
            (BASE_SCROLL_SPEED + self.score() as f32 * 0.22).min(MAX_SCROLL_SPEED);
        self.scroll_accum += scroll_speed * dt;
        let steps = (self.scroll_accum / SLICE_W).floor() as usize;
        self.scroll_accum -= steps as f32 * SLICE_W;

        for _ in 0..steps {
            self.slices.pop_front();
            let s = self.next_slice();
            self.slices.push_back(s);
            self.distance += 1.0;

            if self.check_collision() {
                self.crash();
                return true;
            }
        }

        if self.check_collision() {
            self.crash();
            return true;
        }

        self.smoke_timer += dt;
        if self.smoke_timer >= 0.035 {
            self.smoke_timer = 0.0;
            self.smoke.push(Smoke {
                x: self.copter_x - 24.0,
                y: self.copter_y + 2.0,
                size: 8.0,
                age: 0.0,
            });
        }

        for s in &mut self.smoke {
            s.x -= scroll_speed * dt;
            s.age += dt;
            s.size += dt * 10.0;
        }
        self.smoke.retain(|s| s.x > -20.0 && s.age < 0.55);
        false
    }

    fn check_collision(&self) -> bool {
        let left_x = self.copter_x - 18.0;
        let right_x = self.copter_x + 20.0;
        let top_y = self.copter_y - 11.0;
        let bot_y = self.copter_y + 12.0;

        let start_idx = ((left_x / SLICE_W).floor().max(0.0)) as usize;
        let end_idx = ((right_x / SLICE_W).ceil().max(0.0)) as usize;

        for idx in start_idx..=end_idx {
            if let Some(slice) = self.slices.get(idx) {
                if top_y <= slice.ceil || bot_y >= slice.floor {
                    return true;
                }
                if let Some((ot, ob)) = slice.obstacle {
                    if bot_y >= ot && top_y <= ob {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn crash(&mut self) {
        self.state = GameState::GameOver;
        let score = self.score();
        if score > self.best_score {
            self.best_score = score;
            save_best_score(score);
        }
    }
}

fn draw_game(game: &Game, sound_status: &str) {
    let sx = screen_width() / WORLD_W;
    let sy = screen_height() / WORLD_H;

    clear_background(Color::from_rgba(10, 14, 18, 255));

    let cave_color = Color::from_rgba(32, 195, 72, 255);
    let brick_color = Color::from_rgba(68, 235, 105, 255);

    for (i, slice) in game.slices.iter().enumerate() {
        let x = (i as f32 * SLICE_W - game.scroll_accum) * sx;
        let w = SLICE_W * sx + 1.0;

        draw_rectangle(x, HUD_H * sy, w, (slice.ceil - HUD_H) * sy, cave_color);
        draw_rectangle(x, slice.floor * sy, w, (WORLD_H - slice.floor) * sy, cave_color);

        if let Some((ot, ob)) = slice.obstacle {
            draw_rectangle(x, ot * sy, w, (ob - ot) * sy, brick_color);
        }
    }

    for s in &game.smoke {
        let alpha = ((1.0 - s.age / 0.55).clamp(0.0, 1.0) * 180.0) as u8;
        draw_rectangle(
            (s.x - s.size * 0.5) * sx,
            (s.y - s.size * 0.5) * sy,
            s.size * sx,
            s.size * sy,
            Color::from_rgba(180, 190, 200, alpha),
        );
    }

    draw_block_copter(game, sx, sy);

    // HUD bar
    draw_rectangle(0.0, 0.0, screen_width(), HUD_H * sy, Color::from_rgba(18, 28, 38, 245));
    draw_line(
        0.0,
        HUD_H * sy,
        screen_width(),
        HUD_H * sy,
        2.0,
        Color::from_rgba(40, 200, 160, 255),
    );
    let hud_text = format!(
        "COPTER   |   SCORE: {:>5}   |   BEST: {:>5}   |   {}   |   Hold Click/Space: Climb   M: Mute   R: Restart",
        game.score(),
        game.best_score,
        sound_status
    );
    draw_text(&hud_text, 14.0 * sx, 22.0 * sy, 18.0 * sy.min(sx), SKYBLUE);

    if game.state == GameState::Ready {
        let msg = "HOLD LEFT CLICK OR SPACE TO FLY";
        let dims = measure_text(msg, None, (28.0 * sy.min(sx)) as u16, 1.0);
        draw_rectangle(
            screen_width() * 0.5 - dims.width * 0.5 - 18.0,
            screen_height() * 0.5 - 24.0,
            dims.width + 36.0,
            46.0,
            Color::from_rgba(0, 0, 0, 190),
        );
        draw_text(
            msg,
            screen_width() * 0.5 - dims.width * 0.5,
            screen_height() * 0.5 + 8.0,
            28.0 * sy.min(sx),
            YELLOW,
        );
    } else if game.state == GameState::GameOver {
        let msg = format!(
            "CRASHED!  SCORE: {}  (BEST: {})  -  CLICK OR PRESS SPACE / R",
            game.score(),
            game.best_score
        );
        let font_sz = 24.0 * sy.min(sx);
        let dims = measure_text(&msg, None, font_sz as u16, 1.0);
        draw_rectangle(
            screen_width() * 0.5 - dims.width * 0.5 - 18.0,
            screen_height() * 0.5 - 24.0,
            dims.width + 36.0,
            46.0,
            Color::from_rgba(140, 20, 20, 225),
        );
        draw_text(
            &msg,
            screen_width() * 0.5 - dims.width * 0.5,
            screen_height() * 0.5 + 7.0,
            font_sz,
            WHITE,
        );
    }
}

fn draw_block_copter(game: &Game, sx: f32, sy: f32) {
    let cx = game.copter_x;
    let cy = game.copter_y;

    if game.state == GameState::GameOver {
        draw_rectangle((cx - 20.0) * sx, (cy - 14.0) * sy, 40.0 * sx, 28.0 * sy, RED);
        draw_rectangle((cx - 12.0) * sx, (cy - 20.0) * sy, 24.0 * sx, 40.0 * sy, ORANGE);
        draw_rectangle((cx - 7.0) * sx, (cy - 7.0) * sy, 14.0 * sx, 14.0 * sy, YELLOW);
        return;
    }

    let body = Color::from_rgba(70, 220, 245, 255);
    let glass = Color::from_rgba(225, 245, 255, 255);
    let rotor = Color::from_rgba(250, 215, 60, 255);
    let skid = Color::from_rgba(150, 165, 180, 255);

    // Spinning top rotor width oscillates
    let rotor_w = match (game.rotor_tick as usize) % 4 {
        0 => 48.0,
        2 => 16.0,
        _ => 34.0,
    };
    draw_rectangle((cx - rotor_w * 0.5) * sx, (cy - 14.0) * sy, rotor_w * sx, 4.0 * sy, rotor);
    // Rotor mast
    draw_rectangle((cx - 2.0) * sx, (cy - 10.0) * sy, 5.0 * sx, 4.0 * sy, skid);

    // Main fuselage & cabin
    draw_rectangle((cx - 12.0) * sx, (cy - 6.0) * sy, 28.0 * sx, 14.0 * sy, body);
    draw_rectangle((cx + 16.0) * sx, (cy - 2.0) * sy, 6.0 * sx, 9.0 * sy, body);
    // Cockpit glass
    draw_rectangle((cx + 4.0) * sx, (cy - 4.0) * sy, 11.0 * sx, 7.0 * sy, glass);

    // Tail boom + spinning tail rotor
    draw_rectangle((cx - 24.0) * sx, (cy - 2.0) * sy, 12.0 * sx, 5.0 * sy, body);
    let tail_h = if (game.rotor_tick as usize) % 2 == 0 {
        12.0
    } else {
        5.0
    };
    draw_rectangle(
        (cx - 26.0) * sx,
        (cy - tail_h * 0.5) * sy,
        4.0 * sx,
        tail_h * sy,
        rotor,
    );

    // Landing skids
    draw_rectangle((cx - 7.0) * sx, (cy + 8.0) * sy, 3.0 * sx, 3.0 * sy, skid);
    draw_rectangle((cx + 7.0) * sx, (cy + 8.0) * sy, 3.0 * sx, 3.0 * sy, skid);
    draw_rectangle((cx - 12.0) * sx, (cy + 11.0) * sy, 28.0 * sx, 3.0 * sy, skid);
}

fn highscore_path() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| {
        PathBuf::from(h)
            .join(".local/share/copter-gui")
            .join("highscore")
    })
}

fn load_best_score() -> u64 {
    highscore_path()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

fn save_best_score(score: u64) {
    if let Some(path) = highscore_path() {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(path, score.to_string());
    }
}

fn window_conf() -> Conf {
    Conf {
        window_title: "Copter".to_owned(),
        window_width: WORLD_W as i32,
        window_height: WORLD_H as i32,
        window_resizable: true,
        ..Default::default()
    }
}

#[macroquad::main(window_conf)]
async fn main() {
    let audio = AudioEngine::new();
    let mut game = Game::new(load_best_score());

    loop {
        let dt = get_frame_time().min(0.05);

        if is_key_pressed(KeyCode::Q) || is_key_pressed(KeyCode::Escape) {
            break;
        }
        if is_key_pressed(KeyCode::M) {
            audio.toggle_mute();
        }
        if is_key_pressed(KeyCode::R) {
            game.reset();
        }

        let input_pressed = is_key_pressed(KeyCode::Space)
            || is_key_pressed(KeyCode::Up)
            || is_key_pressed(KeyCode::W)
            || is_mouse_button_pressed(MouseButton::Left);

        let input_held = is_key_down(KeyCode::Space)
            || is_key_down(KeyCode::Up)
            || is_key_down(KeyCode::W)
            || is_mouse_button_down(MouseButton::Left);

        match game.state {
            GameState::Ready => {
                if input_pressed {
                    game.state = GameState::Playing;
                }
            }
            GameState::GameOver => {
                if input_pressed {
                    game.reset();
                }
            }
            GameState::Playing => {}
        }

        let crashed = game.update(dt, input_held);
        if crashed {
            audio.play_crash();
        }
        audio.set_state(game.state == GameState::Playing, input_held);

        let sound_status = if !audio.is_available() {
            "SOUND: N/A"
        } else if audio.is_muted() {
            "SOUND: OFF"
        } else {
            "SOUND: ON"
        };

        draw_game(&game, sound_status);
        next_frame().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cave_remains_passable_over_many_slices() {
        let mut game = Game::new(0);
        for _ in 0..1000 {
            let s = game.next_slice();
            assert!(s.floor - s.ceil >= 120.0, "gap too small");
            if let Some((ot, ob)) = s.obstacle {
                assert!(ot > s.ceil && ob < s.floor);
            }
            game.slices.pop_front();
            game.slices.push_back(s);
            game.distance += 1.0;
        }
    }

    #[test]
    fn bricks_are_multi_slice_wide() {
        let mut game = Game::new(0);
        let mut max_run = 0usize;
        let mut current_run = 0usize;
        for _ in 0..2000 {
            let s = game.next_slice();
            if s.obstacle.is_some() {
                current_run += 1;
                max_run = max_run.max(current_run);
            } else {
                current_run = 0;
            }
            game.slices.pop_front();
            game.slices.push_back(s);
            game.distance += 1.0;
        }
        assert!(max_run >= 5, "expected bricks >= 5 slices wide, got {}", max_run);
    }

    #[test]
    fn collision_detects_walls_and_bricks() {
        let mut game = Game::new(0);
        assert!(!game.check_collision());

        game.copter_y = HUD_H + 10.0;
        assert!(game.check_collision(), "should collide with ceiling");

        game.copter_y = WORLD_H - 10.0;
        assert!(game.check_collision(), "should collide with floor");

        game.copter_y = WORLD_H * 0.5;
        let idx = (game.copter_x / SLICE_W) as usize;
        game.slices[idx].obstacle = Some((game.copter_y - 20.0, game.copter_y + 20.0));
        assert!(game.check_collision(), "should collide with brick");
    }
}
