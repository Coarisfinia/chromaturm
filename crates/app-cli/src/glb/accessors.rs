use super::schema::{GltfAccessor, GltfBufferView};
use super::{
    CHUNK_TYPE_BIN, CHUNK_TYPE_JSON, COMPONENT_FLOAT, COMPONENT_UNSIGNED_BYTE,
    COMPONENT_UNSIGNED_INT, COMPONENT_UNSIGNED_SHORT, GLB_MAGIC, GLB_VERSION_2, GlbError,
    MODE_TRIANGLE_FAN, MODE_TRIANGLE_STRIP, MODE_TRIANGLES,
};

pub(super) fn parse_glb_container(bytes: &[u8]) -> Result<(&[u8], &[u8]), GlbError> {
    if bytes.len() < 12 {
        return Err(GlbError::InvalidHeader(format!(
            "file too small ({} bytes, minimum 12)",
            bytes.len()
        )));
    }
    if &bytes[0..4] != GLB_MAGIC {
        return Err(GlbError::InvalidHeader(
            "missing 'glTF' magic bytes".to_string(),
        ));
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != GLB_VERSION_2 {
        return Err(GlbError::InvalidHeader(format!(
            "unsupported GLB version {version} (expected 2)"
        )));
    }
    let declared_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    if declared_len < 12 || declared_len > bytes.len() {
        return Err(GlbError::InvalidHeader(format!(
            "declared GLB length {declared_len} out of bounds for {} bytes",
            bytes.len()
        )));
    }

    let mut offset = 12usize;
    let mut json_chunk: Option<&[u8]> = None;
    let mut bin_chunk: &[u8] = &[];

    while offset < declared_len {
        let header_end = offset.checked_add(8).ok_or(GlbError::TruncatedChunk {
            offset,
            declared: 8,
        })?;
        if header_end > declared_len {
            return Err(GlbError::TruncatedChunk {
                offset,
                declared: 8,
            });
        }
        let chunk_len = u32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]) as usize;
        let chunk_type = &bytes[offset + 4..offset + 8];
        let chunk_end = header_end
            .checked_add(chunk_len)
            .ok_or(GlbError::TruncatedChunk {
                offset,
                declared: chunk_len,
            })?;
        if chunk_end > declared_len {
            return Err(GlbError::TruncatedChunk {
                offset,
                declared: chunk_len,
            });
        }
        let payload = &bytes[header_end..chunk_end];
        if chunk_type == CHUNK_TYPE_JSON && json_chunk.is_none() {
            json_chunk = Some(payload);
        } else if chunk_type == CHUNK_TYPE_BIN && bin_chunk.is_empty() {
            bin_chunk = payload;
        }
        offset = chunk_end;
    }

    let json = json_chunk.ok_or(GlbError::MissingJsonChunk)?;
    Ok((json, bin_chunk))
}

pub(super) fn extract_buffer_view<'a>(
    bin: &'a [u8],
    views: &[GltfBufferView],
    view_idx: usize,
) -> Result<&'a [u8], GlbError> {
    let view = views.get(view_idx).ok_or_else(|| {
        GlbError::InvalidAccessor(format!("bufferView index {view_idx} out of bounds"))
    })?;
    let end = view
        .byte_offset
        .checked_add(view.byte_length)
        .ok_or_else(|| {
            GlbError::InvalidAccessor(format!("bufferView {view_idx} byte range overflow"))
        })?;
    if end > bin.len() {
        return Err(GlbError::InvalidAccessor(format!(
            "bufferView {view_idx} range {}..{end} exceeds BIN chunk size {}",
            view.byte_offset,
            bin.len()
        )));
    }
    Ok(&bin[view.byte_offset..end])
}

const MAX_VIRTUAL_ACCESSOR_ELEMENTS: usize = 10_000_000;

fn validate_accessor_span(
    label: &str,
    acc_idx: usize,
    count: usize,
    byte_offset: usize,
    stride: usize,
    elem_size: usize,
    slice_len: usize,
) -> Result<(), GlbError> {
    if count == 0 {
        return Ok(());
    }
    let last_offset = byte_offset
        .checked_add((count - 1).checked_mul(stride).ok_or_else(|| {
            GlbError::InvalidAccessor(format!("{label} accessor {acc_idx} stride overflow"))
        })?)
        .ok_or_else(|| {
            GlbError::InvalidAccessor(format!("{label} accessor {acc_idx} byte offset overflow"))
        })?;
    let required_end = last_offset.checked_add(elem_size).ok_or_else(|| {
        GlbError::InvalidAccessor(format!("{label} accessor {acc_idx} end byte overflow"))
    })?;
    if required_end > slice_len {
        return Err(GlbError::InvalidAccessor(format!(
            "{label} accessor {acc_idx} requires {required_end} bytes (count={count}), exceeding bufferView length {slice_len}"
        )));
    }
    Ok(())
}

pub(super) fn read_vec3_f32_accessor(
    accessors: &[GltfAccessor],
    views: &[GltfBufferView],
    bin: &[u8],
    acc_idx: usize,
) -> Result<Vec<[f32; 3]>, GlbError> {
    let acc = accessors.get(acc_idx).ok_or_else(|| {
        GlbError::InvalidAccessor(format!("POSITION accessor {acc_idx} out of bounds"))
    })?;
    if acc.component_type != COMPONENT_FLOAT || acc.accessor_type != "VEC3" {
        return Err(GlbError::InvalidAccessor(format!(
            "POSITION accessor {acc_idx} must be FLOAT VEC3 (got componentType={}, type={})",
            acc.component_type, acc.accessor_type
        )));
    }
    let Some(view_idx) = acc.buffer_view else {
        if acc.count > MAX_VIRTUAL_ACCESSOR_ELEMENTS {
            return Err(GlbError::InvalidAccessor(format!(
                "POSITION accessor {acc_idx} without bufferView has excessive count {}",
                acc.count
            )));
        }
        return Ok(vec![[0.0; 3]; acc.count]);
    };
    let view = views
        .get(view_idx)
        .ok_or_else(|| GlbError::InvalidAccessor(format!("bufferView {view_idx} out of bounds")))?;
    let slice = extract_buffer_view(bin, views, view_idx)?;
    let elem_size = 12usize;
    let stride = view.byte_stride.unwrap_or(elem_size);
    if stride < elem_size {
        return Err(GlbError::InvalidAccessor(format!(
            "bufferView {view_idx} stride {stride} smaller than VEC3 size {elem_size}"
        )));
    }
    validate_accessor_span(
        "POSITION",
        acc_idx,
        acc.count,
        acc.byte_offset,
        stride,
        elem_size,
        slice.len(),
    )?;

    let mut out = Vec::with_capacity(acc.count);
    for i in 0..acc.count {
        let start = acc.byte_offset + i * stride;
        let x = f32::from_le_bytes([
            slice[start],
            slice[start + 1],
            slice[start + 2],
            slice[start + 3],
        ]);
        let y = f32::from_le_bytes([
            slice[start + 4],
            slice[start + 5],
            slice[start + 6],
            slice[start + 7],
        ]);
        let z = f32::from_le_bytes([
            slice[start + 8],
            slice[start + 9],
            slice[start + 10],
            slice[start + 11],
        ]);
        out.push([x, y, z]);
    }
    Ok(out)
}

pub(super) fn read_indices_accessor(
    accessors: &[GltfAccessor],
    views: &[GltfBufferView],
    bin: &[u8],
    acc_idx: usize,
) -> Result<Vec<usize>, GlbError> {
    let acc = accessors.get(acc_idx).ok_or_else(|| {
        GlbError::InvalidAccessor(format!("indices accessor {acc_idx} out of bounds"))
    })?;
    if acc.accessor_type != "SCALAR" {
        return Err(GlbError::InvalidAccessor(format!(
            "indices accessor {acc_idx} must be SCALAR (got {})",
            acc.accessor_type
        )));
    }
    let elem_size = match acc.component_type {
        COMPONENT_UNSIGNED_BYTE => 1usize,
        COMPONENT_UNSIGNED_SHORT => 2usize,
        COMPONENT_UNSIGNED_INT => 4usize,
        other => {
            return Err(GlbError::InvalidAccessor(format!(
                "indices accessor {acc_idx} unsupported componentType {other}"
            )));
        }
    };
    let Some(view_idx) = acc.buffer_view else {
        if acc.count > MAX_VIRTUAL_ACCESSOR_ELEMENTS {
            return Err(GlbError::InvalidAccessor(format!(
                "indices accessor {acc_idx} without bufferView has excessive count {}",
                acc.count
            )));
        }
        return Ok(vec![0; acc.count]);
    };
    let view = views
        .get(view_idx)
        .ok_or_else(|| GlbError::InvalidAccessor(format!("bufferView {view_idx} out of bounds")))?;
    let slice = extract_buffer_view(bin, views, view_idx)?;
    let stride = view.byte_stride.unwrap_or(elem_size);
    if stride < elem_size {
        return Err(GlbError::InvalidAccessor(format!(
            "indices bufferView {view_idx} stride {stride} < {elem_size}"
        )));
    }
    validate_accessor_span(
        "indices",
        acc_idx,
        acc.count,
        acc.byte_offset,
        stride,
        elem_size,
        slice.len(),
    )?;

    let mut out = Vec::with_capacity(acc.count);
    for i in 0..acc.count {
        let start = acc.byte_offset + i * stride;
        let val = match acc.component_type {
            COMPONENT_UNSIGNED_BYTE => slice[start] as usize,
            COMPONENT_UNSIGNED_SHORT => {
                u16::from_le_bytes([slice[start], slice[start + 1]]) as usize
            }
            COMPONENT_UNSIGNED_INT => u32::from_le_bytes([
                slice[start],
                slice[start + 1],
                slice[start + 2],
                slice[start + 3],
            ]) as usize,
            _ => unreachable!(),
        };
        out.push(val);
    }
    Ok(out)
}

pub(super) fn read_animation_input_max(
    accessors: &[GltfAccessor],
    views: &[GltfBufferView],
    bin: &[u8],
    acc_idx: usize,
) -> Result<f32, GlbError> {
    let acc = accessors.get(acc_idx).ok_or_else(|| {
        GlbError::InvalidAccessor(format!("animation input accessor {acc_idx} out of bounds"))
    })?;
    if let Some(max_vals) = &acc.max
        && let Some(&first) = max_vals.first()
        && first.is_finite()
    {
        return Ok(first.max(0.0));
    }
    if acc.component_type != COMPONENT_FLOAT || acc.accessor_type != "SCALAR" {
        return Ok(0.0);
    }
    let Some(view_idx) = acc.buffer_view else {
        return Ok(0.0);
    };
    let view = views
        .get(view_idx)
        .ok_or_else(|| GlbError::InvalidAccessor(format!("bufferView {view_idx} out of bounds")))?;
    let slice = extract_buffer_view(bin, views, view_idx)?;
    let stride = view.byte_stride.unwrap_or(4);
    if stride < 4 {
        return Err(GlbError::InvalidAccessor(format!(
            "animation input bufferView {view_idx} stride {stride} < 4"
        )));
    }
    validate_accessor_span(
        "animation input",
        acc_idx,
        acc.count,
        acc.byte_offset,
        stride,
        4,
        slice.len(),
    )?;

    let mut max_t = 0.0_f32;
    for i in 0..acc.count {
        let start = acc.byte_offset + i * stride;
        let t = f32::from_le_bytes([
            slice[start],
            slice[start + 1],
            slice[start + 2],
            slice[start + 3],
        ]);
        if t.is_finite() && t > max_t {
            max_t = t;
        }
    }
    Ok(max_t)
}

pub(super) fn extract_triangles(mode: u32, indices: &[usize]) -> Vec<[usize; 3]> {
    match mode {
        MODE_TRIANGLES => indices.as_chunks::<3>().0.to_vec(),
        MODE_TRIANGLE_STRIP => {
            if indices.len() < 3 {
                return Vec::new();
            }
            (0..indices.len() - 2)
                .map(|i| {
                    if i % 2 == 0 {
                        [indices[i], indices[i + 1], indices[i + 2]]
                    } else {
                        [indices[i + 1], indices[i], indices[i + 2]]
                    }
                })
                .collect()
        }
        MODE_TRIANGLE_FAN => {
            if indices.len() < 3 {
                return Vec::new();
            }
            (1..indices.len() - 1)
                .map(|i| [indices[0], indices[i], indices[i + 1]])
                .collect()
        }
        _ => Vec::new(),
    }
}
