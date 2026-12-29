//! Variable-payload codec for food tiles. Fail closed on truncated or unknown input.

use crate::error::FoodError;
use crate::types::{
    EvidenceClass, FoodAssertion, FoodDict, FoodRecord, IdentityStatus, NutrientValue,
    RetentionFactor, SealRole, SealState, SourceTier, ZeroKind, LAYOUT_VERSION,
};

const MAGIC: &[u8; 8] = b"S3AFD01\0";

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn rest(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], FoodError> {
        if self.rest() < n {
            return Err(FoodError::Decode("truncated food payload".into()));
        }
        let slice = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, FoodError> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32, FoodError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn f64(&mut self) -> Result<f64, FoodError> {
        let b = self.take(8)?;
        Ok(f64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn bytes_n<const N: usize>(&mut self) -> Result<[u8; N], FoodError> {
        let b = self.take(N)?;
        let mut out = [0u8; N];
        out.copy_from_slice(b);
        Ok(out)
    }

    fn string(&mut self) -> Result<String, FoodError> {
        let len = self.u32()? as usize;
        let b = self.take(len)?;
        String::from_utf8(b.to_vec()).map_err(|_| FoodError::Decode("invalid utf-8".into()))
    }
}

fn put_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn put_f64(buf: &mut Vec<u8>, v: f64) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn put_str(buf: &mut Vec<u8>, s: &str) {
    put_u32(buf, s.len() as u32);
    buf.extend_from_slice(s.as_bytes());
}

fn header(tile_type: u32, count: u32) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(MAGIC);
    put_u32(&mut buf, LAYOUT_VERSION);
    put_u32(&mut buf, tile_type);
    put_u32(&mut buf, count);
    buf
}

fn read_header(cur: &mut Cursor<'_>, expected_tile: u32) -> Result<u32, FoodError> {
    let magic = cur.take(8)?;
    if magic != MAGIC {
        return Err(FoodError::Decode("bad food tile magic".into()));
    }
    let version = cur.u32()?;
    if version != LAYOUT_VERSION {
        return Err(FoodError::Decode(format!(
            "unsupported food layout version {version}"
        )));
    }
    let tile = cur.u32()?;
    if tile != expected_tile {
        return Err(FoodError::Decode(format!(
            "tile type mismatch: expected {expected_tile}, got {tile}"
        )));
    }
    cur.u32()
}

fn encode_nutrient(buf: &mut Vec<u8>, n: &NutrientValue) {
    put_u32(buf, n.nutrient_id);
    match n.amount {
        Some(v) => {
            buf.push(1);
            put_f64(buf, v);
        }
        None => {
            buf.push(0);
            put_f64(buf, 0.0);
        }
    }
    put_str(buf, &n.unit);
    buf.push(n.zero_kind.as_u8());
    put_u32(buf, n.zero_kind.policy_version());
    put_str(buf, &n.source_code);
}

fn decode_nutrient(cur: &mut Cursor<'_>) -> Result<NutrientValue, FoodError> {
    let nutrient_id = cur.u32()?;
    let present = cur.u8()?;
    let raw = cur.f64()?;
    let unit = cur.string()?;
    let kind_byte = cur.u8()?;
    let policy = cur.u32()?;
    let source_code = cur.string()?;
    let zero_kind = ZeroKind::from_u8(kind_byte, policy)
        .ok_or_else(|| FoodError::Decode(format!("unknown ZeroKind {kind_byte}")))?;
    let amount = match (present, zero_kind) {
        (_, ZeroKind::NotMeasured) => None,
        (1, _) => Some(raw),
        (0, _) => None,
        _ => return Err(FoodError::Decode("invalid nutrient amount flag".into())),
    };
    if matches!(zero_kind, ZeroKind::NotMeasured) && amount.is_some() {
        return Err(FoodError::Decode(
            "NotMeasured nutrient must not carry an amount".into(),
        ));
    }
    Ok(NutrientValue {
        nutrient_id,
        amount,
        unit,
        zero_kind,
        source_code,
    })
}

pub fn encode_food(buf: &mut Vec<u8>, food: &FoodRecord) {
    put_str(buf, &food.identity_key);
    put_u32(buf, food.fdc_id);
    match food.ndb_number {
        Some(n) => {
            buf.push(1);
            put_u32(buf, n);
        }
        None => {
            buf.push(0);
            put_u32(buf, 0);
        }
    }
    put_str(buf, &food.description);
    buf.push(food.source_tier.as_u8());
    put_str(buf, &food.source_code);
    put_str(buf, &food.release);
    buf.push(food.status.as_u8());
    put_u32(buf, food.nutrients.len() as u32);
    for n in &food.nutrients {
        encode_nutrient(buf, n);
    }
    buf.extend_from_slice(&food.source_id);
    buf.extend_from_slice(&food.content_hash);
    buf.extend_from_slice(&food.origin_ptr);
}

fn decode_food(cur: &mut Cursor<'_>) -> Result<FoodRecord, FoodError> {
    let identity_key = cur.string()?;
    if identity_key.is_empty() {
        return Err(FoodError::MissingField("identity_key"));
    }
    let fdc_id = cur.u32()?;
    let ndb_present = cur.u8()?;
    let ndb_raw = cur.u32()?;
    let ndb_number = match ndb_present {
        1 => Some(ndb_raw),
        0 => None,
        _ => return Err(FoodError::Decode("invalid ndb flag".into())),
    };
    let description = cur.string()?;
    let tier = SourceTier::from_u8(cur.u8()?)
        .ok_or_else(|| FoodError::Decode("unknown source tier".into()))?;
    let source_code = cur.string()?;
    let release = cur.string()?;
    let status = IdentityStatus::from_u8(cur.u8()?)
        .ok_or_else(|| FoodError::Decode("unknown identity status".into()))?;
    let n_count = cur.u32()? as usize;
    let mut nutrients = Vec::with_capacity(n_count);
    for _ in 0..n_count {
        nutrients.push(decode_nutrient(cur)?);
    }
    Ok(FoodRecord {
        identity_key,
        fdc_id,
        ndb_number,
        description,
        source_tier: tier,
        source_code,
        release,
        status,
        nutrients,
        source_id: cur.bytes_n::<16>()?,
        content_hash: cur.bytes_n::<32>()?,
        origin_ptr: cur.bytes_n::<16>()?,
    })
}

pub fn encode_foods(tile_type: u32, foods: &[FoodRecord]) -> Vec<u8> {
    let mut buf = header(tile_type, foods.len() as u32);
    for food in foods {
        encode_food(&mut buf, food);
    }
    buf
}

pub fn decode_foods(tile_type: u32, payload: &[u8]) -> Result<Vec<FoodRecord>, FoodError> {
    let mut cur = Cursor::new(payload);
    let count = read_header(&mut cur, tile_type)? as usize;
    let mut foods = Vec::with_capacity(count);
    for _ in 0..count {
        foods.push(decode_food(&mut cur)?);
    }
    if cur.rest() != 0 {
        return Err(FoodError::Decode("trailing bytes in food tile".into()));
    }
    Ok(foods)
}

fn encode_assertion(buf: &mut Vec<u8>, a: &FoodAssertion) {
    put_str(buf, &a.identity_key);
    put_str(buf, &a.subject);
    put_str(buf, &a.claim);
    buf.push(a.evidence_class.as_u8());
    buf.push(a.seal_role.as_u8());
    put_str(buf, &a.sealed_by);
    put_str(buf, &a.alg);
    put_u32(buf, a.alg_version);
    buf.push(a.seal_state.as_u8());
    buf.extend_from_slice(&a.verified_against_content_hash);
    match &a.carried_from_release {
        Some(r) => {
            buf.push(1);
            put_str(buf, r);
        }
        None => buf.push(0),
    }
    buf.push(if a.needs_reverification { 1 } else { 0 });
}

fn decode_assertion(cur: &mut Cursor<'_>) -> Result<FoodAssertion, FoodError> {
    let identity_key = cur.string()?;
    let subject = cur.string()?;
    let claim = cur.string()?;
    let evidence_class = EvidenceClass::from_u8(cur.u8()?)
        .ok_or_else(|| FoodError::Decode("unknown evidence class".into()))?;
    let seal_role = SealRole::from_u8(cur.u8()?)
        .ok_or_else(|| FoodError::Decode("unknown seal role".into()))?;
    let sealed_by = cur.string()?;
    let alg = cur.string()?;
    let alg_version = cur.u32()?;
    let seal_state = SealState::from_u8(cur.u8()?)
        .ok_or_else(|| FoodError::Decode("unknown seal state".into()))?;
    let verified_against_content_hash = cur.bytes_n::<32>()?;
    let carried_from_release = match cur.u8()? {
        1 => Some(cur.string()?),
        0 => None,
        _ => return Err(FoodError::Decode("invalid carried_from flag".into())),
    };
    let needs_reverification = match cur.u8()? {
        1 => true,
        0 => false,
        _ => return Err(FoodError::Decode("invalid reverification flag".into())),
    };
    Ok(FoodAssertion {
        identity_key,
        subject,
        claim,
        evidence_class,
        seal_role,
        sealed_by,
        alg,
        alg_version,
        seal_state,
        verified_against_content_hash,
        carried_from_release,
        needs_reverification,
    })
}

pub fn encode_assertions(tile_type: u32, assertions: &[FoodAssertion]) -> Vec<u8> {
    let mut buf = header(tile_type, assertions.len() as u32);
    for a in assertions {
        encode_assertion(&mut buf, a);
    }
    buf
}

pub fn decode_assertions(tile_type: u32, payload: &[u8]) -> Result<Vec<FoodAssertion>, FoodError> {
    let mut cur = Cursor::new(payload);
    let count = read_header(&mut cur, tile_type)? as usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(decode_assertion(&mut cur)?);
    }
    if cur.rest() != 0 {
        return Err(FoodError::Decode("trailing bytes in assertion tile".into()));
    }
    Ok(out)
}

pub fn encode_dict(tile_type: u32, dict: &FoodDict) -> Vec<u8> {
    let mut buf = header(tile_type, 1);
    put_u32(&mut buf, dict.version);
    put_u32(&mut buf, dict.energy_precedence.len() as u32);
    for id in &dict.energy_precedence {
        put_u32(&mut buf, *id);
    }
    buf.push(if dict.retention_enabled_in_storage {
        1
    } else {
        0
    });
    put_u32(&mut buf, dict.retention_factors.len() as u32);
    for factor in &dict.retention_factors {
        put_str(&mut buf, &factor.food_identity_key);
        put_u32(&mut buf, factor.nutrient_id);
        put_f64(&mut buf, factor.factor);
        put_u32(&mut buf, factor.formula_version);
    }
    put_u32(&mut buf, dict.ui_source_labels.len() as u32);
    for label in &dict.ui_source_labels {
        put_str(&mut buf, label);
    }
    buf
}

pub fn decode_dict(tile_type: u32, payload: &[u8]) -> Result<FoodDict, FoodError> {
    let mut cur = Cursor::new(payload);
    let count = read_header(&mut cur, tile_type)?;
    if count != 1 {
        return Err(FoodError::Decode(
            "food_dict must contain one record".into(),
        ));
    }
    let version = cur.u32()?;
    let n_energy = cur.u32()? as usize;
    let mut energy_precedence = Vec::with_capacity(n_energy);
    for _ in 0..n_energy {
        energy_precedence.push(cur.u32()?);
    }
    let retention_enabled_in_storage = match cur.u8()? {
        1 => true,
        0 => false,
        _ => return Err(FoodError::Decode("invalid retention flag".into())),
    };
    let n_ret = cur.u32()? as usize;
    let mut retention_factors = Vec::with_capacity(n_ret);
    for _ in 0..n_ret {
        retention_factors.push(RetentionFactor {
            food_identity_key: cur.string()?,
            nutrient_id: cur.u32()?,
            factor: cur.f64()?,
            formula_version: cur.u32()?,
        });
    }
    let n_labels = cur.u32()? as usize;
    let mut ui_source_labels = Vec::with_capacity(n_labels);
    for _ in 0..n_labels {
        ui_source_labels.push(cur.string()?);
    }
    if cur.rest() != 0 {
        return Err(FoodError::Decode("trailing bytes in food_dict".into()));
    }
    Ok(FoodDict {
        version,
        energy_precedence,
        retention_factors,
        retention_enabled_in_storage,
        ui_source_labels,
    })
}

pub fn encode_identity(tile_type: u32, foods: &[FoodRecord]) -> Vec<u8> {
    let current: Vec<&FoodRecord> = foods
        .iter()
        .filter(|f| f.status.visible_by_default())
        .collect();
    let mut buf = header(tile_type, current.len() as u32);
    for food in current {
        put_str(&mut buf, &food.identity_key);
        put_u32(&mut buf, food.fdc_id);
        buf.push(food.source_tier.as_u8());
        put_str(&mut buf, &food.release);
        buf.push(food.status.as_u8());
    }
    buf
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoodIndexEntry {
    pub identity_key: String,
    pub fdc_id: u32,
    pub description: String,
}

pub fn encode_index(tile_type: u32, foods: &[FoodRecord]) -> Vec<u8> {
    let current: Vec<&FoodRecord> = foods
        .iter()
        .filter(|f| f.status.visible_by_default())
        .collect();
    let mut buf = header(tile_type, current.len() as u32);
    for food in current {
        put_str(&mut buf, &food.identity_key);
        put_u32(&mut buf, food.fdc_id);
        put_str(&mut buf, &food.description);
    }
    buf
}

pub fn decode_index(tile_type: u32, payload: &[u8]) -> Result<Vec<FoodIndexEntry>, FoodError> {
    let mut cur = Cursor::new(payload);
    let count = read_header(&mut cur, tile_type)?;
    // Do not preallocate from an unchecked wire count; grow incrementally.
    let mut out = Vec::new();
    for _ in 0..count {
        let identity_key = cur.string()?;
        let fdc_id = cur.u32()?;
        let description = cur.string()?;
        out.push(FoodIndexEntry {
            identity_key,
            fdc_id,
            description,
        });
    }
    if cur.rest() != 0 {
        return Err(FoodError::Decode(format!(
            "trailing {} bytes in food_index",
            cur.rest()
        )));
    }
    Ok(out)
}

pub fn payload_hash(payload: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(payload).into()
}
