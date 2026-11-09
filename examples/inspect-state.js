// Run in the current renderer with evaluate_js({path:'examples/inspect-state.js'}).
return {
  width: api.width,
  height: api.height,
  state: api.state,
  fontBytes: api.font.pixels.length,
};
