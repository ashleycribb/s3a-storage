#![no_std]

use s3a_core::{HyperTileHeader, SimplexHull, MAX_HULL_DIMENSIONS};

/// Calculates the dot product of two float slices.
pub fn dot_product(a: &[f32], b: &[f32]) -> f32 {
    let len = a.len().min(b.len());
    let mut sum0 = 0.0f32;
    let mut sum1 = 0.0f32;
    let mut sum2 = 0.0f32;
    let mut sum3 = 0.0f32;

    let chunks_a = a[..len].chunks_exact(4);
    let chunks_b = b[..len].chunks_exact(4);
    let remainder_a = chunks_a.remainder();
    let remainder_b = chunks_b.remainder();

    for (ca, cb) in chunks_a.zip(chunks_b) {
        sum0 += ca[0] * cb[0];
        sum1 += ca[1] * cb[1];
        sum2 += ca[2] * cb[2];
        sum3 += ca[3] * cb[3];
    }

    let mut total = sum0 + sum1 + sum2 + sum3;
    for (x, y) in remainder_a.iter().zip(remainder_b.iter()) {
        total += x * y;
    }
    total
}

/// Calculates squared Euclidean distance between two float slices.
pub fn euclidean_distance_sq(a: &[f32], b: &[f32]) -> f32 {
    let len = a.len().min(b.len());
    let mut sum0 = 0.0f32;
    let mut sum1 = 0.0f32;
    let mut sum2 = 0.0f32;
    let mut sum3 = 0.0f32;

    let chunks_a = a[..len].chunks_exact(4);
    let chunks_b = b[..len].chunks_exact(4);
    let remainder_a = chunks_a.remainder();
    let remainder_b = chunks_b.remainder();

    for (ca, cb) in chunks_a.zip(chunks_b) {
        let d0 = ca[0] - cb[0];
        let d1 = ca[1] - cb[1];
        let d2 = ca[2] - cb[2];
        let d3 = ca[3] - cb[3];

        sum0 += d0 * d0;
        sum1 += d1 * d1;
        sum2 += d2 * d2;
        sum3 += d3 * d3;
    }

    let mut total = sum0 + sum1 + sum2 + sum3;
    for (x, y) in remainder_a.iter().zip(remainder_b.iter()) {
        let d = x - y;
        total += d * d;
    }
    total
}

fn sqrt_approx(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut guess = x;
    for _ in 0..10 {
        guess = 0.5 * (guess + x / guess);
    }
    guess
}

/// Calculates cosine similarity between two float slices.
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    let dot = dot_product(a, b);
    let norm_a = dot_product(a, a);
    let norm_b = dot_product(b, b);

    if norm_a <= 0.0 || norm_b <= 0.0 {
        0.0
    } else {
        let sqrt_a = sqrt_approx(norm_a);
        let sqrt_b = sqrt_approx(norm_b);
        if sqrt_a <= 0.0 || sqrt_b <= 0.0 {
            0.0
        } else {
            dot / (sqrt_a * sqrt_b)
        }
    }
}

pub fn can_reject_tile_time(
    header: &HyperTileHeader,
    query_min_ts: u64,
    query_max_ts: u64,
) -> bool {
    if header.record_count == 0 {
        return true;
    }
    header.max_timestamp < query_min_ts || header.min_timestamp > query_max_ts
}

pub fn can_reject_tile_point(hull: &SimplexHull, query_point: &[f32]) -> bool {
    if hull.dim == 0 {
        return false;
    }
    let dim = (hull.dim as usize)
        .min(MAX_HULL_DIMENSIONS)
        .min(query_point.len());
    for i in 0..dim {
        if query_point[i] < hull.min_bounds[i] || query_point[i] > hull.max_bounds[i] {
            return true;
        }
    }
    false
}

pub fn can_reject_tile_range(hull: &SimplexHull, query_min: &[f32], query_max: &[f32]) -> bool {
    if hull.dim == 0 {
        return false;
    }
    let dim = (hull.dim as usize)
        .min(MAX_HULL_DIMENSIONS)
        .min(query_min.len())
        .min(query_max.len());

    for i in 0..dim {
        if query_max[i] < hull.min_bounds[i] || query_min[i] > hull.max_bounds[i] {
            return true;
        }
    }
    false
}

/// Computes a hash for Bloom filtering using hardware-friendly bit dispersion.
#[inline(always)]
fn bloom_hash(key: u64, seed: u16, salt: u32) -> usize {
    let mut h = key.wrapping_mul(0x517cc1b727220a95) ^ ((seed as u64) << 32) ^ (salt as u64);
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51afd7ed558ccd);
    h ^= h >> 33;
    (h as usize) % 960 // 15 u64 words = 960 bits
}

/// Inserts a 64-bit key (e.g. sensor_id, metric_id, actor_id) into a 960-bit Bloom filter.
pub fn bloom_filter_insert(filter: &mut [u64; 15], key: u64, seed: u16) {
    let bit0 = bloom_hash(key, seed, 0x1B873593);
    let bit1 = bloom_hash(key, seed, 0x85EBCA6B);
    let bit2 = bloom_hash(key, seed, 0xC2B2AE35);

    filter[bit0 / 64] |= 1 << (bit0 % 64);
    filter[bit1 / 64] |= 1 << (bit1 % 64);
    filter[bit2 / 64] |= 1 << (bit2 % 64);
}

/// Checks if a 64-bit key might be present in the 960-bit Bloom filter.
#[inline(always)]
pub fn bloom_filter_contains(filter: &[u64; 15], key: u64, seed: u16) -> bool {
    let bit0 = bloom_hash(key, seed, 0x1B873593);
    if (filter[bit0 / 64] & (1 << (bit0 % 64))) == 0 {
        return false;
    }
    let bit1 = bloom_hash(key, seed, 0x85EBCA6B);
    if (filter[bit1 / 64] & (1 << (bit1 % 64))) == 0 {
        return false;
    }
    let bit2 = bloom_hash(key, seed, 0xC2B2AE35);
    if (filter[bit2 / 64] & (1 << (bit2 % 64))) == 0 {
        return false;
    }
    true
}

/// Probabilistic Discrete ID Rejection: Rejects the tile if the Bloom filter confirms
/// the discrete ID (sensor_id, actor_id, metric_id) is NOT present in this tile.
pub fn can_reject_tile_bloom(header: &HyperTileHeader, key: u64) -> bool {
    if header.filter.filter_type == 0 {
        return false; // Filter not initialized
    }
    !bloom_filter_contains(&header.filter.bits, key, header.filter.hash_seed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use s3a_core::{HyperTileHeader, SimplexHull};

    #[test]
    fn test_dot_product() {
        let a = [1.0, 2.0, 3.0, 4.0, 5.0];
        let b = [2.0, 0.5, 1.0, -1.0, 2.0];
        // 2 + 1 + 3 - 4 + 10 = 12
        assert_eq!(dot_product(&a, &b), 12.0);
    }

    #[test]
    fn test_euclidean_distance_sq() {
        let a = [1.0, 2.0, 3.0];
        let b = [4.0, 6.0, 3.0];
        // (3)^2 + (4)^2 + (0)^2 = 25
        assert_eq!(euclidean_distance_sq(&a, &b), 25.0);
    }

    #[test]
    fn test_cosine_similarity() {
        let a = [1.0, 0.0, 0.0];
        let b = [2.0, 0.0, 0.0];
        let c = [0.0, 1.0, 0.0];

        assert!((cosine_similarity(&a, &b) - 1.0).abs() < 1e-5);
        assert!((cosine_similarity(&a, &c) - 0.0).abs() < 1e-5);
    }

    #[test]
    fn test_tile_rejection() {
        let mut header = HyperTileHeader::new(1, 0);
        header.record_count = 10;
        header.min_timestamp = 100;
        header.max_timestamp = 200;

        assert!(can_reject_tile_time(&header, 300, 400));
        assert!(can_reject_tile_time(&header, 0, 50));
        assert!(!can_reject_tile_time(&header, 150, 250));

        let mut hull = SimplexHull::empty();
        hull.dim = 2;
        hull.min_bounds[0] = 0.0;
        hull.max_bounds[0] = 10.0;
        hull.min_bounds[1] = 0.0;
        hull.max_bounds[1] = 10.0;

        assert!(!can_reject_tile_point(&hull, &[5.0, 5.0]));
        assert!(can_reject_tile_point(&hull, &[15.0, 5.0]));

        assert!(!can_reject_tile_range(&hull, &[2.0, 2.0], &[8.0, 8.0]));
        assert!(can_reject_tile_range(&hull, &[12.0, 12.0], &[20.0, 20.0]));
    }

    #[test]
    fn test_simd_bloom_filter_rejection() {
        let mut header = HyperTileHeader::new(1, 0);
        header.filter.filter_type = 1;
        header.filter.hash_seed = 0x533A;

        bloom_filter_insert(&mut header.filter.bits, 42, header.filter.hash_seed);
        bloom_filter_insert(&mut header.filter.bits, 101, header.filter.hash_seed);

        // Keys 42 and 101 must be contained
        assert!(!can_reject_tile_bloom(&header, 42));
        assert!(!can_reject_tile_bloom(&header, 101));

        // An arbitrary uninserted key must be rejected (false negative is impossible)
        assert!(can_reject_tile_bloom(&header, 9999999));
    }
}
