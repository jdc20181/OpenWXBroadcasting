//! One keyframe / easing system for 3D and 2D: a `Track<T>` of keyframes, each with the easing
//! used to arrive at it. 2D graphics can use it too (it is plain data, no 3D types needed).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Easing {
    Linear,
    EaseIn,
    EaseOut,
    #[default]
    EaseInOut,
    /// Fast start, long soft landing (broadcast camera moves).
    ExpoOut,
    /// Hold the previous value, then jump.
    Step,
}

impl Easing {
    /// Eased progress for linear progress `t` (clamped to 0..1).
    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Easing::Linear => t,
            Easing::EaseIn => t * t * t,
            Easing::EaseOut => 1.0 - (1.0 - t).powi(3),
            Easing::EaseInOut => {
                if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
            }
            Easing::ExpoOut => {
                if t >= 1.0 { 1.0 } else { 1.0 - 2f32.powf(-10.0 * t) }
            }
            Easing::Step => {
                if t >= 1.0 { 1.0 } else { 0.0 }
            }
        }
    }
}

/// Values that can be blended between keyframes.
pub trait Lerp: Copy {
    fn lerp(self, to: Self, t: f32) -> Self;
}

impl Lerp for f32 {
    fn lerp(self, to: f32, t: f32) -> f32 {
        self + (to - self) * t
    }
}

impl Lerp for super::math::Vec3 {
    fn lerp(self, to: Self, t: f32) -> Self {
        super::math::Vec3::lerp(self, to, t)
    }
}

impl Lerp for [f32; 2] {
    fn lerp(self, to: Self, t: f32) -> Self {
        [self[0].lerp(to[0], t), self[1].lerp(to[1], t)]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Key<T> {
    /// Seconds from the start of the track.
    pub time: f32,
    pub value: T,
    /// Easing used on the way INTO this key.
    pub ease: Easing,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Track<T> {
    pub keys: Vec<Key<T>>,
}

impl<T: Lerp> Track<T> {
    pub fn new() -> Self {
        Track { keys: Vec::new() }
    }

    /// Add a key (kept in time order).
    pub fn key(mut self, time: f32, value: T, ease: Easing) -> Self {
        let at = self.keys.partition_point(|k| k.time <= time);
        self.keys.insert(at, Key { time, value, ease });
        self
    }

    pub fn duration(&self) -> f32 {
        self.keys.last().map_or(0.0, |k| k.time)
    }

    /// The value at `time` (held before the first key and after the last).
    pub fn sample(&self, time: f32) -> Option<T> {
        let first = self.keys.first()?;
        if time <= first.time {
            return Some(first.value);
        }
        for w in self.keys.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            if time <= b.time {
                let span = (b.time - a.time).max(1e-6);
                return Some(a.value.lerp(b.value, b.ease.apply((time - a.time) / span)));
            }
        }
        self.keys.last().map(|k| k.value)
    }
}

/// A value easing toward a target over a fixed time, restarted whenever the target changes
/// (the tilted map's camera move between views).
#[derive(Clone, Copy, Debug)]
pub struct Tween<T: Lerp> {
    pub from: T,
    pub to: T,
    pub start: f32,
    pub duration: f32,
    pub ease: Easing,
}

impl<T: Lerp + PartialEq> Tween<T> {
    pub fn at_rest(value: T) -> Self {
        Tween { from: value, to: value, start: 0.0, duration: 0.0, ease: Easing::EaseInOut }
    }

    pub fn value(&self, now: f32) -> T {
        if self.duration <= 0.0 {
            return self.to;
        }
        self.from.lerp(self.to, self.ease.apply((now - self.start) / self.duration))
    }

    /// Head for `target` from wherever the value is at `now`.
    pub fn retarget(&mut self, target: T, now: f32, duration: f32) {
        if target != self.to {
            self.from = self.value(now);
            self.to = target;
            self.start = now;
            self.duration = duration;
        }
    }
}
