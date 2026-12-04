# Audio visualizers
Madamiru includes built-in audio visualizers
and lets you add your own custom visualizers written in
[WGSL](https://www.w3.org/TR/WGSL/).

## Configuration
* Global defaults:
  Open the settings and go to the audio section to select a visualizer mode,
  override the theme, and enable or disable specific visualizers.
* Group overrides:
  Open a group's settings and go to the visualizer tab to override its behavior.
* Player overrides:
  Hover over an audio player and click the visualizer button in the top-left
  to select one or more visualizers for that player.
  Selecting multiple visualizers will display them all in a sub-grid.

## Custom visualizers
Place `.wgsl` files in the `visualizers` subfolder of the
[application folder](/docs/help/application-folder.md).
The global settings have a button to open this folder,
as well as a button to reload any new or changed visualizers.

[header.wgsl](/visualizers/common/header.wgsl) is automatically prepended to every visualizer.
It provides the vertex shader, audio/uniform data, previous-frame feedback, and helper functions.

Your file only needs to define `fs_main`:

```wgsl
// @vis name: Simple spectrum

@fragment
fn fs_main(in: VisVertexOutput) -> @location(0) vec4<f32> {
    let bg = vis_theme_backdrop(in.uv);
    let level = vis_band_level(in.uv.x);
    let bar = 1.0 - smoothstep(level - 0.02, level, 1.0 - in.uv.y);
    let col = vis_glow(bg, vis_theme_accent(), bar);
    return vec4<f32>(col, 1.0);
}
```

### Directives
You can configure metadata with `// @vis` comment directives:

* `// @vis name: <title>`
  * Display name shown in the UI (defaults to the filename without `.wgsl`).
* `// @vis particles`
  * Enable the GPU compute particle pass with 200,000 particles.
* `// @vis particles: <count>`
  * Enable the GPU compute particle pass with a custom particle count (between `1` and `500000`).

When particles are enabled,
[particle.wgsl](/visualizers/common/particle.wgsl) is also prepended to the visualizer,
and your file must define `@compute @workgroup_size(64) fn sim(...)`.

### References
* [Common header](/visualizers/common/header.wgsl)
* [Particle header](/visualizers/common/particle.wgsl)
* [Built-in visualizers](/visualizers/effects/)

### Notes
* The `Vis`, `vis_`, and `VIS_` identifier prefixes are reserved by the built-in headers.
* If a custom visualizer fails to compile, the application skips it and [logs the error](/docs/help/logging.md).
