//! Where the sun stands at a time of day, latitude and date.
//!
//! The model is the usual low-precision one: the sun's declination follows
//! the day of the year, the hour angle follows local solar time (noon is the
//! sun's highest point, with no equation of time), and the sun is a point.
//! It is accurate to about a degree, plenty for lighting a scene.

/// The tilt of the Earth's axis, in degrees.
const AXIAL_TILT_DEGREES: f64 = 23.44;
/// Days in the declination cycle.
const YEAR_DAYS: f64 = 365.;
/// The December solstice falls about ten days before the first of January.
const SOLSTICE_OFFSET_DAYS: f64 = 10.;

/// When and where the sun is observed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SolarTime {
    /// Local solar time in hours, 0 to below 24. Noon is 12.
    pub hour: f32,
    /// Degrees north of the equator; southern latitudes are negative.
    pub latitude_degrees: f32,
    /// 1 is the first of January, 366 the last day of a leap year.
    pub day_of_year: u16,
    /// The compass direction of the scene's −Z axis, in degrees clockwise
    /// from north seen from above: 0 when −Z points north, 90 when it points east.
    pub north_degrees: f32,
}

/// The unit direction from the scene toward the sun, in scene axes
/// (+Y up). Below the horizon its Y component is negative.
pub fn sun_direction(time: SolarTime) -> [f32; 3] {
    let declination = (-AXIAL_TILT_DEGREES
        * ((360. / YEAR_DAYS) * (f64::from(time.day_of_year) + SOLSTICE_OFFSET_DAYS))
            .to_radians()
            .cos())
    .to_radians();
    let hour_angle = (15. * (f64::from(time.hour) - 12.)).to_radians();
    let latitude = f64::from(time.latitude_degrees).to_radians();
    // Local east, north and up components of the direction to the sun.
    let east = -declination.cos() * hour_angle.sin();
    let north =
        declination.sin() * latitude.cos() - declination.cos() * hour_angle.cos() * latitude.sin();
    let up =
        declination.sin() * latitude.sin() + declination.cos() * hour_angle.cos() * latitude.cos();
    // North is −Z turned clockwise by the scene's heading; east is a
    // further quarter turn clockwise.
    let heading = f64::from(time.north_degrees).to_radians();
    let north_axis = [-heading.sin(), 0., -heading.cos()];
    let east_axis = [heading.cos(), 0., -heading.sin()];
    let direction: [f64; 3] = std::array::from_fn(|axis| {
        east * east_axis[axis] + north * north_axis[axis] + if axis == 1 { up } else { 0. }
    });
    let length = direction
        .iter()
        .map(|value| value * value)
        .sum::<f64>()
        .sqrt();
    direction.map(|value| (value / length) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The March equinox, when the declination is close to zero.
    const EQUINOX: u16 = 80;

    fn time(hour: f32, latitude_degrees: f32, north_degrees: f32) -> SolarTime {
        SolarTime {
            hour,
            latitude_degrees,
            day_of_year: EQUINOX,
            north_degrees,
        }
    }

    fn close(actual: [f32; 3], expected: [f32; 3]) {
        let error = actual
            .iter()
            .zip(expected)
            .map(|(a, b)| (a - b).abs())
            .fold(0., f32::max);
        // About two degrees: the equinox declination is not exactly zero.
        assert!(error < 0.04, "{actual:?} is not close to {expected:?}");
    }

    #[test]
    fn equinox_noon_on_the_equator_is_overhead() {
        close(sun_direction(time(12., 0., 0.)), [0., 1., 0.]);
    }

    #[test]
    fn the_sun_rises_in_the_east_and_sets_in_the_west() {
        close(sun_direction(time(6., 0., 0.)), [1., 0., 0.]);
        close(sun_direction(time(18., 0., 0.)), [-1., 0., 0.]);
    }

    #[test]
    fn southern_noon_sun_stands_to_the_north() {
        let latitude = -37.8_f32;
        let elevation = (90. - latitude.abs()).to_radians();
        close(
            sun_direction(time(12., latitude, 0.)),
            [0., elevation.sin(), -elevation.cos()],
        );
    }

    #[test]
    fn heading_turns_the_compass_under_the_scene() {
        // With −Z pointing east, the sun rises along −Z and north lies a
        // quarter turn anticlockwise from −Z, along −X.
        close(sun_direction(time(6., 0., 90.)), [0., 0., -1.]);
        let latitude = -45_f32;
        let elevation = 45_f32.to_radians();
        close(
            sun_direction(time(12., latitude, 90.)),
            [-elevation.cos(), elevation.sin(), 0.],
        );
    }

    #[test]
    fn midnight_sun_is_below_the_horizon() {
        assert!(sun_direction(time(0., 30., 0.))[1] < 0.);
    }

    #[test]
    fn summer_days_are_higher_than_winter_days() {
        let at = |day_of_year| {
            sun_direction(SolarTime {
                hour: 12.,
                latitude_degrees: 50.,
                day_of_year,
                north_degrees: 0.,
            })[1]
        };
        // Northern midsummer and midwinter.
        assert!(at(172) > at(355) + 0.5);
    }
}
