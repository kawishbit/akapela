//! Song time is the position within the Backing Track as recorded, which is
//! what the seek bar, the clock, and later the Lyrics screen show. Wall time
//! is what the listener's clock measures. Tempo is the exchange rate.

/// The song time reached after `wall_ms` of playback from `start_song_ms` at `tempo_percent`.
pub fn song_time_after(start_song_ms: f64, wall_ms: f64, tempo_percent: f64) -> f64 {
    start_song_ms + wall_ms * (tempo_percent / 100.0)
}

/// The wall time it takes to play `song_ms` of the Backing Track at `tempo_percent`.
pub fn wall_time_for(song_ms: f64, tempo_percent: f64) -> f64 {
    song_ms * (100.0 / tempo_percent)
}

/// Where a position within a Take's clip sits on the Backing Track's own
/// timeline. A Take is a short clip cut out of a long song, so the Review
/// screen is really watching two clocks: the clip's own, from zero, and the
/// song's, from wherever the singer started.
pub fn take_song_position(start_position_ms: f64, vocal_elapsed_ms: f64) -> f64 {
    start_position_ms + vocal_elapsed_ms
}

/// The reverse: how far into a Take's clip a song position lands, clamped to
/// the clip's own span. The Backing Track runs on before and after a Take, but
/// the Review screen only ever plays the Take, so a song position outside it
/// resolves to the nearest end of the clip rather than to nothing.
pub fn take_elapsed_at(start_position_ms: f64, song_position_ms: f64, take_duration_ms: f64) -> f64 {
    (song_position_ms - start_position_ms).min(take_duration_ms).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_full_tempo_song_time_advances_with_the_clock() {
        assert_eq!(song_time_after(10_000.0, 5_000.0, 100.0), 15_000.0);
    }

    #[test]
    fn at_half_tempo_a_second_on_the_clock_is_half_a_second_of_song() {
        assert_eq!(song_time_after(10_000.0, 5_000.0, 50.0), 12_500.0);
    }

    #[test]
    fn at_one_hundred_fifty_percent_the_song_runs_ahead_of_the_clock() {
        assert_eq!(song_time_after(0.0, 4_000.0, 150.0), 6_000.0);
    }

    #[test]
    fn no_time_elapsed_is_the_same_position_at_any_tempo() {
        assert_eq!(song_time_after(42_000.0, 0.0, 75.0), 42_000.0);
    }

    #[test]
    fn wall_time_is_song_time_through_the_tempo() {
        assert_eq!(wall_time_for(6_000.0, 150.0), 4_000.0);
        assert_eq!(song_time_after(0.0, wall_time_for(12_500.0, 80.0), 80.0), 12_500.0);
    }

    #[test]
    fn the_top_of_a_take_is_the_song_position_it_was_started_from() {
        assert_eq!(take_song_position(90_000.0, 0.0), 90_000.0);
    }

    #[test]
    fn a_position_in_the_clip_is_that_far_past_where_the_take_started() {
        assert_eq!(take_song_position(90_000.0, 12_500.0), 102_500.0);
    }

    #[test]
    fn a_take_sung_from_the_top_of_the_song_puts_both_clocks_together() {
        assert_eq!(take_song_position(0.0, 12_500.0), 12_500.0);
    }

    #[test]
    fn a_song_position_inside_the_take_is_how_far_into_the_clip_it_is() {
        assert_eq!(take_elapsed_at(90_000.0, 102_500.0, 45_000.0), 12_500.0);
    }

    #[test]
    fn round_trips_with_take_song_position() {
        assert_eq!(take_elapsed_at(90_000.0, take_song_position(90_000.0, 12_500.0), 45_000.0), 12_500.0);
    }

    #[test]
    fn a_song_position_before_the_take_clamps_to_the_top_of_the_clip() {
        assert_eq!(take_elapsed_at(90_000.0, 30_000.0, 45_000.0), 0.0);
    }

    #[test]
    fn a_song_position_past_the_take_clamps_to_the_end_of_the_clip() {
        assert_eq!(take_elapsed_at(90_000.0, 200_000.0, 45_000.0), 45_000.0);
    }

    #[test]
    fn the_end_of_the_clip_is_itself_in_range() {
        assert_eq!(take_elapsed_at(90_000.0, 135_000.0, 45_000.0), 45_000.0);
    }
}
