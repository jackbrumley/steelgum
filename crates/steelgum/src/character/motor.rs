//! The character motor: a deterministic state machine stepped once per tick
//! from the player's intent and the world's collision queries.

use serde::{Deserialize, Serialize};

use super::profile::{CharacterProfile, Climb, Jump, Look, Stance, Vault};
use super::stamina::{Effort, Reserve, Stamina};
use super::traversal::{Advance, Reach, Traversal, plan_climb, plan_vault};
use super::world::{Body, BodyShape, CharacterWorld, POSITION_QUANTUM};

/// A body that rose this much less than asked, in metres, hit a ceiling.
/// Four position steps at the world's edge, so rounding never reads as a
/// ceiling anywhere in the world.
const CEILING_TOLERANCE: f32 = 4. * POSITION_QUANTUM;
/// A body that covers no more than this in a tick, in metres, stands
/// still for stamina, as when it presses against a wall. Four position
/// steps at the world's edge, so rounding never reads as walking.
const STILL_DISTANCE: f32 = 4. * POSITION_QUANTUM;

/// What the character is doing, as runners publish it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MotionPhase {
    Grounded,
    Airborne,
    Climbing,
    Vaulting,
}

/// The motor's state machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Motion {
    Grounded,
    /// Rising or falling at a vertical speed in metres per second.
    Airborne {
        vertical_speed: f32,
    },
    Climbing(Traversal),
    Vaulting(Traversal),
}

/// What the player or a script asks of the character this tick. It is a
/// plain value, so a client can send its intent for each tick to a server,
/// and a server or a rollback can replay it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Intent {
    /// `[right, forward]`, each from -1 to 1, relative to the facing.
    pub movement: [f32; 2],
    /// Scripted turns, `[yaw left, pitch up]` in degrees.
    pub look_degrees: [f32; 2],
    /// Mouse motion, `[right, down]` in pixels, turned by the profile's
    /// sensitivity and `look_scale`.
    pub look_pixels: [f32; 2],
    /// The player's own sensitivity, multiplying the profile's: 1 is as authored.
    pub look_scale: f32,
    /// The jump action was pressed this tick.
    pub jump: bool,
    /// The tier whose action is held, if any.
    pub tier: Option<String>,
    /// The stance whose toggle was pressed this tick, if any.
    pub toggle_stance: Option<String>,
    /// How far what the character stands on moved since the last tick,
    /// such as a lift, in metres.
    pub carry: [f32; 3],
}

/// Something that happened during a step.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MotorEvent {
    Jumped,
    Landed,
    ClimbStarted,
    VaultStarted,
    /// A climb or vault reached its landing.
    TraversalFinished,
    /// Something stood in a climb or vault's path, so the body dropped.
    TraversalBlocked,
    StanceChanged {
        stance: String,
    },
    /// A toggled stance did not fit where the body is.
    StanceBlocked {
        stance: String,
    },
    Exhausted,
}

/// A character's movement state. The profile is passed to every call, so a
/// reloaded profile applies on the next tick.
///
/// Stepping is deterministic: the same profile, state, intent, world and
/// tick length always give the same state, with no clock, randomness or
/// hash-ordered iteration. The state is a plain value that serialises
/// exactly, so it can be snapshotted and restored for rollback, or sent
/// for reconciliation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterMotor {
    feet: [f32; 3],
    yaw_degrees: f32,
    pitch_degrees: f32,
    /// World X and Z, metres per second.
    velocity: [f32; 2],
    motion: Motion,
    stance: String,
    tier: String,
    stamina: Stamina,
    ground: Option<String>,
    /// Horizontal distance covered in the last step, per second.
    speed: f32,
}

impl CharacterMotor {
    /// A character standing in its start stance at `feet`, facing `yaw_degrees`.
    pub fn new(profile: &CharacterProfile, feet: [f32; 3], yaw_degrees: f32) -> Self {
        Self {
            feet,
            yaw_degrees,
            pitch_degrees: 0.,
            velocity: [0.; 2],
            motion: Motion::Grounded,
            stance: profile.start_stance.clone(),
            tier: profile.base_tier.clone(),
            stamina: Stamina::full(&profile.stamina),
            ground: None,
            speed: 0.,
        }
    }

    /// Put the character somewhere at rest, as a capture shot or a restart
    /// does. It keeps its stance and stamina.
    pub fn place(&mut self, feet: [f32; 3], yaw_degrees: f32, pitch_degrees: f32) {
        self.feet = feet;
        self.yaw_degrees = yaw_degrees;
        self.pitch_degrees = pitch_degrees;
        self.velocity = [0.; 2];
        self.motion = Motion::Grounded;
        self.ground = None;
        self.speed = 0.;
    }

    /// Keep the state valid under an edited profile: a stance or tier the
    /// profile no longer has returns to its start stance or base tier, and
    /// stamina stays within the pool.
    pub fn refit(&mut self, profile: &CharacterProfile) {
        if profile.stance(&self.stance).is_none() {
            self.stance.clone_from(&profile.start_stance);
        }
        if profile.tier(&self.tier).is_none() {
            self.tier.clone_from(&profile.base_tier);
        }
        self.stamina.refit(&profile.stamina);
    }

    pub fn feet(&self) -> [f32; 3] {
        self.feet
    }

    pub fn yaw_degrees(&self) -> f32 {
        self.yaw_degrees
    }

    pub fn pitch_degrees(&self) -> f32 {
        self.pitch_degrees
    }

    /// The horizontal facing in world X and Z, unit length.
    pub fn heading(&self) -> [f32; 2] {
        let (sin, cos) = self.yaw_degrees.to_radians().sin_cos();
        [-sin, -cos]
    }

    pub fn stance(&self) -> &str {
        &self.stance
    }

    pub fn tier(&self) -> &str {
        &self.tier
    }

    pub fn phase(&self) -> MotionPhase {
        match self.motion {
            Motion::Grounded => MotionPhase::Grounded,
            Motion::Airborne { .. } => MotionPhase::Airborne,
            Motion::Climbing(_) => MotionPhase::Climbing,
            Motion::Vaulting(_) => MotionPhase::Vaulting,
        }
    }

    pub fn grounded(&self) -> bool {
        self.motion == Motion::Grounded
    }

    /// Horizontal metres per second over the last step.
    pub fn speed(&self) -> f32 {
        self.speed
    }

    /// The stamina left, or `None` when the profile has no pool.
    pub fn stamina(&self, profile: &CharacterProfile) -> Option<f32> {
        self.stamina.amount(&profile.stamina)
    }

    pub fn exhausted(&self) -> bool {
        self.stamina.reserve() == Reserve::Exhausted
    }

    /// The stable ID of what the character stands on.
    pub fn ground(&self) -> Option<&str> {
        self.ground.as_deref()
    }

    /// The body in its current stance, where it is.
    pub fn body(&self, profile: &CharacterProfile) -> Body {
        Body {
            shape: self.current_stance(profile).shape,
            feet: self.feet,
            yaw_degrees: self.yaw_degrees,
        }
    }

    /// The eye in world space.
    pub fn eye(&self, profile: &CharacterProfile) -> [f32; 3] {
        let [x, y, z] = self.feet;
        [x, y + self.current_stance(profile).eye_height, z]
    }

    /// Advance one tick of `seconds`.
    pub fn step(
        &mut self,
        profile: &CharacterProfile,
        intent: &Intent,
        world: &impl CharacterWorld,
        seconds: f32,
    ) -> Vec<MotorEvent> {
        let mut events = Vec::new();
        self.turn(profile, intent);
        let start = self.feet;
        match self.motion.clone() {
            Motion::Climbing(path) | Motion::Vaulting(path) => {
                self.traverse(path, world, profile, &mut events);
            }
            Motion::Grounded | Motion::Airborne { .. } => {
                self.toggle_stance(profile, intent, world, &mut events);
                let launched = self.launch(profile, intent, world, seconds, &mut events);
                if !launched {
                    self.walk(profile, intent, world, seconds, &mut events);
                }
            }
        }
        let moved = [self.feet[0] - start[0], self.feet[2] - start[2]];
        self.speed = moved[0].hypot(moved[1]) / seconds;
        let effort = match self.motion {
            Motion::Grounded if self.speed * seconds > STILL_DISTANCE => Effort::Moving {
                rate: profile
                    .tier(&self.tier)
                    .map_or(0., |tier| tier.stamina_per_second),
            },
            Motion::Grounded => Effort::Idle,
            _ => Effort::Busy,
        };
        let was_exhausted = self.exhausted();
        self.stamina.tick(&profile.stamina, effort, seconds);
        if self.exhausted() && !was_exhausted {
            events.push(MotorEvent::Exhausted);
        }
        events
    }

    /// The stance the body is in. `new` and `refit` keep it among the
    /// profile's stances; a profile swapped in without `refit` that lacks
    /// it moves in its first stance.
    fn current_stance<'a>(&self, profile: &'a CharacterProfile) -> &'a Stance {
        match profile.stance(&self.stance) {
            Some(stance) => stance,
            None => &profile.stances[0],
        }
    }

    fn turn(&mut self, profile: &CharacterProfile, intent: &Intent) {
        let Look::Free {
            degrees_per_pixel,
            pitch_degrees: [low, high],
        } = profile.look
        else {
            return;
        };
        let scale = degrees_per_pixel * intent.look_scale;
        let [yaw, pitch] = intent.look_degrees;
        let [right, down] = intent.look_pixels;
        self.yaw_degrees = (self.yaw_degrees + yaw - right * scale).rem_euclid(360.);
        self.pitch_degrees = (self.pitch_degrees + pitch - down * scale).clamp(low, high);
    }

    fn toggle_stance(
        &mut self,
        profile: &CharacterProfile,
        intent: &Intent,
        world: &impl CharacterWorld,
        events: &mut Vec<MotorEvent>,
    ) {
        let Some(toggled) = &intent.toggle_stance else {
            return;
        };
        if self.motion != Motion::Grounded {
            return;
        }
        let target = if *toggled == self.stance {
            &profile.start_stance
        } else {
            toggled
        };
        let Some(stance) = profile.stance(target) else {
            return;
        };
        let body = Body {
            shape: stance.shape,
            ..self.body(profile)
        };
        if world.body_fits(body) {
            self.stance.clone_from(target);
            events.push(MotorEvent::StanceChanged {
                stance: target.clone(),
            });
        } else {
            events.push(MotorEvent::StanceBlocked {
                stance: target.clone(),
            });
        }
    }

    /// Jump, climb or vault when the jump action asks for it. Returns
    /// whether a climb or vault started, which replaces walking this tick.
    fn launch(
        &mut self,
        profile: &CharacterProfile,
        intent: &Intent,
        world: &impl CharacterWorld,
        seconds: f32,
        events: &mut Vec<MotorEvent>,
    ) -> bool {
        let Jump::Impulse {
            speed,
            stamina_cost,
            ..
        } = profile.jump
        else {
            return false;
        };
        if !intent.jump || self.motion != Motion::Grounded || !self.current_stance(profile).can_jump
        {
            return false;
        }
        let [right, forward] = intent.movement;
        let still = right == 0. && forward == 0.;
        let started = if forward > 0. {
            self.start_vault(profile, world, seconds)
        } else if still {
            self.start_climb(profile, world, seconds)
        } else {
            None
        };
        match started {
            Some((motion, cost, event)) => {
                self.motion = motion;
                self.velocity = [0.; 2];
                self.stamina.spend(&profile.stamina, cost);
                events.push(event);
                true
            }
            None => {
                self.motion = Motion::Airborne {
                    vertical_speed: speed,
                };
                self.stamina.spend(&profile.stamina, stamina_cost);
                events.push(MotorEvent::Jumped);
                false
            }
        }
    }

    fn start_climb(
        &self,
        profile: &CharacterProfile,
        world: &impl CharacterWorld,
        seconds: f32,
    ) -> Option<(Motion, f32, MotorEvent)> {
        let Climb::Ledge {
            max_height,
            forward,
            clearance,
            seconds: phases,
            stamina_cost,
        } = profile.climb
        else {
            return None;
        };
        let reach = Reach {
            step_height: profile.step_height,
            reach: profile.reach,
            max_height,
            clearance,
            seconds: phases,
        };
        let path = plan_climb(
            world,
            self.body(profile),
            self.heading(),
            &reach,
            forward,
            seconds,
        )?;
        Some((
            Motion::Climbing(path),
            stamina_cost,
            MotorEvent::ClimbStarted,
        ))
    }

    fn start_vault(
        &self,
        profile: &CharacterProfile,
        world: &impl CharacterWorld,
        seconds: f32,
    ) -> Option<(Motion, f32, MotorEvent)> {
        let Vault::Over {
            max_height,
            max_depth,
            max_drop,
            beyond,
            clearance,
            seconds: phases,
            stamina_cost,
        } = profile.vault
        else {
            return None;
        };
        let reach = Reach {
            step_height: profile.step_height,
            reach: profile.reach,
            max_height,
            clearance,
            seconds: phases,
        };
        let path = plan_vault(
            world,
            self.body(profile),
            self.heading(),
            &reach,
            [max_depth, max_drop, beyond],
            seconds,
        )?;
        Some((
            Motion::Vaulting(path),
            stamina_cost,
            MotorEvent::VaultStarted,
        ))
    }

    fn traverse(
        &mut self,
        mut path: Traversal,
        world: &impl CharacterWorld,
        profile: &CharacterProfile,
        events: &mut Vec<MotorEvent>,
    ) {
        match path.advance(world, self.body(profile)) {
            Advance::Moving(feet) => {
                self.feet = feet;
                self.motion = match self.motion {
                    Motion::Vaulting(_) => Motion::Vaulting(path),
                    _ => Motion::Climbing(path),
                };
            }
            Advance::Finished(feet) => {
                self.feet = feet;
                self.motion = Motion::Grounded;
                events.push(MotorEvent::TraversalFinished);
            }
            Advance::Blocked => {
                self.motion = Motion::Airborne { vertical_speed: 0. };
                events.push(MotorEvent::TraversalBlocked);
            }
        }
    }

    /// Steer towards the intended velocity, fall under gravity and move
    /// through the world.
    fn walk(
        &mut self,
        profile: &CharacterProfile,
        intent: &Intent,
        world: &impl CharacterWorld,
        seconds: f32,
        events: &mut Vec<MotorEvent>,
    ) {
        let stance = self.current_stance(profile);
        self.choose_tier(profile, stance, intent);
        let target = self.target_velocity(stance, intent);
        let control = match self.motion {
            Motion::Grounded => 1.,
            _ => profile.air_control,
        };
        let step = stance.acceleration * control * seconds;
        let change = [target[0] - self.velocity[0], target[1] - self.velocity[1]];
        let length = change[0].hypot(change[1]);
        if length <= step {
            self.velocity = target;
        } else {
            let scale = step / length;
            self.velocity = [
                self.velocity[0] + change[0] * scale,
                self.velocity[1] + change[1] * scale,
            ];
        }
        let vertical_speed = match self.motion {
            Motion::Airborne { vertical_speed } => vertical_speed - profile.gravity * seconds,
            // On the ground the world's snap keeps the body on it, down
            // slopes and small ledges alike.
            _ => 0.,
        };
        let [carry_x, carry_y, carry_z] = intent.carry;
        let desired = [
            self.velocity[0] * seconds + carry_x,
            vertical_speed * seconds + carry_y,
            self.velocity[1] * seconds + carry_z,
        ];
        let moved = world.move_body(self.body(profile), desired, profile.move_limits(), seconds);
        let rose = moved.feet[1] - self.feet[1];
        self.feet = moved.feet;
        self.ground = moved.ground.filter(|_| moved.grounded);
        self.motion = match self.motion {
            Motion::Airborne { .. } if vertical_speed > 0. => {
                let blocked = rose < vertical_speed * seconds + carry_y - CEILING_TOLERANCE;
                Motion::Airborne {
                    vertical_speed: if blocked { 0. } else { vertical_speed },
                }
            }
            Motion::Airborne { .. } if moved.grounded => {
                events.push(MotorEvent::Landed);
                Motion::Grounded
            }
            Motion::Airborne { .. } => Motion::Airborne { vertical_speed },
            _ if moved.grounded => Motion::Grounded,
            // Walked off a ledge taller than the snap distance.
            _ => Motion::Airborne { vertical_speed: 0. },
        };
    }

    /// The held tier when this stance has it and stamina allows, otherwise
    /// the base tier.
    fn choose_tier(&mut self, profile: &CharacterProfile, stance: &Stance, intent: &Intent) {
        let allowed = |id: &str| {
            stance.speeds.contains_key(id)
                && profile.tier(id).is_some_and(|tier| {
                    self.stamina
                        .allows(&profile.stamina, tier.stamina_per_second)
                })
        };
        let chosen = intent
            .tier
            .as_deref()
            .filter(|id| allowed(id))
            .unwrap_or(&profile.base_tier);
        if self.tier != chosen {
            self.tier = chosen.to_owned();
        }
    }

    /// World X and Z velocity for the movement intent at the tier's speed.
    /// Diagonal input is no faster than straight input; analog input below
    /// full strength moves proportionally slower.
    fn target_velocity(&self, stance: &Stance, intent: &Intent) -> [f32; 2] {
        let [right, forward] = intent.movement.map(|axis| {
            if axis.is_finite() {
                axis.clamp(-1., 1.)
            } else {
                0.
            }
        });
        // `choose_tier` picks only a tier this stance has a speed for.
        let speed = stance.speeds.get(&self.tier).map_or(0., |speed| *speed);
        let scale = speed / right.hypot(forward).max(1.);
        let (sin, cos) = self.yaw_degrees.to_radians().sin_cos();
        [
            (right * cos - forward * sin) * scale,
            (-right * sin - forward * cos) * scale,
        ]
    }

    /// The shape the body has now.
    pub fn shape(&self, profile: &CharacterProfile) -> BodyShape {
        self.current_stance(profile).shape
    }
}
