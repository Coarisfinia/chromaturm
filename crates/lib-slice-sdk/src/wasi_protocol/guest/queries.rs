use super::*;
impl<R: Read, W: Write> WorldQuery for QueryBridge<'_, R, W> {
    fn get_voxel(&self, pos: VoxelPos) -> VoxelMaterialId {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::GetVoxel(pos))
        {
            Some(WorldQueryResponse::Voxel(mat)) => mat,
            _ => 0,
        }
    }

    fn column_top_y(&self, x: i32, z: i32) -> Option<i32> {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::ColumnTopY { x, z })
        {
            Some(WorldQueryResponse::OptI32(y)) => y,
            _ => None,
        }
    }

    fn entity_transform(&self, entity: EntityId) -> Option<Transform> {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::EntityTransform(entity))
        {
            Some(WorldQueryResponse::OptTransform(t)) => t,
            _ => None,
        }
    }

    fn entity_metadata(&self, entity: EntityId) -> crate::ElementMetadata {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::EntityMetadata(entity))
        {
            Some(WorldQueryResponse::ElementMetadata(meta)) => meta,
            _ => Default::default(),
        }
    }
    fn element_metadata(&self, id: &str) -> crate::ElementMetadata {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::ElementMetadata(id.into()))
        {
            Some(WorldQueryResponse::ElementMetadata(m)) => m,
            _ => Default::default(),
        }
    }
    fn naming_pool(&self, name: &str) -> Option<crate::NamingPool> {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::NamingPool(name.into()))
        {
            Some(WorldQueryResponse::NamingPool(p)) => p,
            _ => None,
        }
    }
    fn entity_has_tag(&self, entity: EntityId, tag: &str) -> bool {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::EntityHasTag {
                entity,
                tag: tag.to_string(),
            }) {
            Some(WorldQueryResponse::Bool(v)) => v,
            _ => false,
        }
    }

    fn entities_with_tag(&self, tag: &str) -> Vec<EntityId> {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::EntitiesWithTag(tag.to_string()))
        {
            Some(WorldQueryResponse::Entities(list)) => list,
            _ => Vec::new(),
        }
    }

    fn entities_in_radius(&self, center: Vec3, radius: f32) -> Vec<EntityId> {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::EntitiesInRadius { center, radius })
        {
            Some(WorldQueryResponse::Entities(list)) => list,
            _ => Vec::new(),
        }
    }

    fn positions(&self, ids: &[EntityId], sky: bool) -> Vec<(EntityId, Vec3)> {
        let mut result = Vec::new();
        for batch in ids.chunks(65536) {
            if let Some(WorldQueryResponse::Positions(values)) = self
                .cell
                .borrow_mut()
                .call_query(WorldQueryRequest::Positions(batch.to_vec(), sky))
            {
                result.extend(values);
            }
        }
        result
    }
    fn entities_in_chunks(&self, c: &[crate::ChunkCoord]) -> Vec<EntityId> {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::Chunks(c.to_vec()))
        {
            Some(WorldQueryResponse::Entities(v)) => v,
            _ => Default::default(),
        }
    }
    fn entities_in_radius_with_tag(&self, p: Vec3, r: f32, t: &str) -> Vec<EntityId> {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::Tagged(p, r, t.to_owned()))
        {
            Some(WorldQueryResponse::Entities(v)) => v,
            _ => Default::default(),
        }
    }
    fn chunk_version(&self, c: crate::ChunkCoord) -> u64 {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::Version(c))
        {
            Some(WorldQueryResponse::Version(v)) => v,
            _ => Default::default(),
        }
    }
    fn has_line_of_sight(&self, a: Vec3, b: Vec3) -> bool {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::Los(a, b))
        {
            Some(WorldQueryResponse::Bool(v)) => v,
            _ => Default::default(),
        }
    }
    fn entities_in_fov(&self, a: Vec3, b: Vec3, r: f32, m: f32) -> Vec<EntityId> {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::Fov(a, b, r, m))
        {
            Some(WorldQueryResponse::Entities(v)) => v,
            _ => Default::default(),
        }
    }
    fn is_reserved(&self, target: EntityId) -> Option<EntityId> {
        match self
            .cell
            .borrow_mut()
            .call_query(WorldQueryRequest::IsReserved(target))
        {
            Some(WorldQueryResponse::OptEntity(e)) => e,
            _ => None,
        }
    }
}
