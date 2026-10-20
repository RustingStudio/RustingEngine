#rusting vertex 1
// Sways every vertex flagged as foliage in the wind.
void vertex(VertexInput i, inout VertexOutput o) {
    if ((i.flags & RUSTING_FLAG_FOLIAGE) != 0u) {
        float phase = i.world_position.x + i.world_position.z;
        o.world_position.x += sin(i.time * 2.0 + phase) * PACK_SWAY * i.uv.y;
    }
}
