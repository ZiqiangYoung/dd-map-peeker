// One WebGL context for the entire map. Each visible formation slot gets a
// small canvas copy, so scrolling, clipping and layout are handled by the DOM.
(() => {
  "use strict";
  if (!window.customElements || !window.IntersectionObserver || !window.createImageBitmap) return;

  const motion = matchMedia("(prefers-reduced-motion: reduce)");
  const visible = new Set();
  const clips = new Map();
  const size = 220;
  const columns = 4;
  const rows = 3;
  let renderer;
  let frame = 0;
  let lastDraw = -Infinity;

  function createRenderer() {
    const surface = document.createElement("canvas");
    const gl = surface.getContext("webgl", {
      alpha: true, premultipliedAlpha: true, antialias: false, depth: false,
    });
    if (!gl) return null;

    const program = gl.createProgram();
    function shader(type, source) {
      const shader = gl.createShader(type);
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      gl.attachShader(program, shader);
      gl.deleteShader(shader);
    }
    shader(gl.VERTEX_SHADER, `
      attribute vec2 uv, p0, p1;
      attribute vec4 c0, c1;
      uniform float blend;
      varying vec2 tex;
      varying vec4 tint;
      void main() {
        gl_Position = vec4(mix(p0, p1, blend), 0.0, 1.0);
        tex = uv;
        tint = mix(c0, c1, blend);
      }`);
    shader(gl.FRAGMENT_SHADER, `
      precision mediump float;
      uniform sampler2D atlas;
      varying vec2 tex;
      varying vec4 tint;
      void main() {
        // Combat textures already have premultiplied alpha.
        gl_FragColor = texture2D(atlas, tex) * vec4(tint.rgb, 1.0) * tint.a;
      }`);
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) return null;
    gl.useProgram(program);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    const blend = gl.getUniformLocation(program, "blend");
    const attributes = ["uv", "p0", "p1", "c0", "c1"].map(name => {
      const index = gl.getAttribLocation(program, name);
      gl.enableVertexAttribArray(index);
      return index;
    });

    function upload(data, image, clip) {
      const buffer = (type, bytes) => {
        const handle = gl.createBuffer();
        gl.bindBuffer(type, handle);
        gl.bufferData(type, bytes, gl.STATIC_DRAW);
        return handle;
      };
      const texture = gl.createTexture();
      gl.bindTexture(gl.TEXTURE_2D, texture);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, image);
      const indices = buffer(gl.ELEMENT_ARRAY_BUFFER, new Uint8Array(data, 28, clip.indices * 2));
      const vertices = buffer(gl.ARRAY_BUFFER, new Uint8Array(data, 28 + clip.indices * 2, clip.bytes));
      clip.release = () => {
        gl.deleteTexture(texture);
        gl.deleteBuffer(indices);
        gl.deleteBuffer(vertices);
      };
      if (gl.getError() !== gl.NO_ERROR) {
        clip.release();
        throw new Error("Unable to upload combat mesh");
      }

      clip.draw = (x, y, width, height, time) => {
        const cursor = (time % clip.duration) / clip.duration * clip.frames;
        const index = Math.floor(cursor);
        const offset = i => clip.vertices * (4 + 8 * (i % clip.frames));
        const [uv, p0, p1, c0, c1] = attributes;
        gl.bindTexture(gl.TEXTURE_2D, texture);
        gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, indices);
        gl.bindBuffer(gl.ARRAY_BUFFER, vertices);
        gl.vertexAttribPointer(uv, 2, gl.UNSIGNED_SHORT, true, 4, 0);
        gl.vertexAttribPointer(p0, 2, gl.SHORT, true, 8, offset(index));
        gl.vertexAttribPointer(p1, 2, gl.SHORT, true, 8, offset(index + 1));
        gl.vertexAttribPointer(c0, 4, gl.UNSIGNED_BYTE, true, 8, offset(index) + 4);
        gl.vertexAttribPointer(c1, 4, gl.UNSIGNED_BYTE, true, 8, offset(index + 1) + 4);
        gl.uniform1f(blend, cursor - index);
        gl.viewport(x + 2, surface.height - y - height + 2, width - 4, height - 4);
        gl.drawElements(gl.TRIANGLES, clip.indices, gl.UNSIGNED_SHORT, 0);
      };
    }

    // Finish the GPU draws together before any canvas reads. Interleaving the
    // two would force a GPU synchronization per enemy on some browsers.
    function paint(slots, time) {
      const batch = columns * rows;
      const cell = Math.max(...slots.map(({ ctx }) => Math.max(ctx.canvas.width, ctx.canvas.height)));
      const width = cell * Math.min(slots.length, columns);
      const height = cell * Math.min(Math.ceil(slots.length / columns), rows);
      if (surface.width !== width) surface.width = width;
      if (surface.height !== height) surface.height = height;
      for (let start = 0; start < slots.length; start += batch) {
        gl.clear(gl.COLOR_BUFFER_BIT);
        const end = Math.min(start + batch, slots.length);
        for (let i = start; i < end; i++) {
          const slot = slots[i];
          const { width, height } = slot.ctx.canvas;
          slot.x = (i - start) % columns * cell;
          slot.y = Math.floor((i - start) / columns) * cell;
          clips.get(slot.url).draw(slot.x, slot.y, width, height, time + slot.phase);
        }
        for (let i = start; i < end; i++) {
          const { ctx, x, y } = slots[i];
          const { width, height } = ctx.canvas;
          ctx.drawImage(surface, x, y, width, height, 0, 0, width, height);
        }
      }
    }

    surface.addEventListener("webglcontextlost", event => {
      event.preventDefault();
      renderer = null;
      sync();
    });
    surface.addEventListener("webglcontextrestored", () => {
      renderer = undefined;
      sync();
    });
    return { upload, paint };
  }

  async function load(url, clip) {
    const { signal } = clip.controller;
    const response = await fetch(url + "/idle", { signal });
    if (response.status !== 200) return;
    const data = await response.arrayBuffer();
    // DDM1 header and buffers are emitted by monster/playback.rs.
    const header = new DataView(data);
    if (header.getUint32(0) !== 0x44444d31) return;
    clip.vertices = header.getUint32(4, true);
    clip.indices = header.getUint32(8, true);
    clip.frames = header.getUint32(12, true);
    clip.duration = header.getFloat32(16, true);
    const w = header.getFloat32(20, true);
    const h = header.getFloat32(24, true);
    const scale = (size - 4) / Math.max(w, h);
    clip.width = Math.max(1, Math.round(w * scale)) + 4;
    clip.height = Math.max(1, Math.round(h * scale)) + 4;
    clip.bytes = clip.vertices * (4 + 8 * clip.frames);
    const start = 28 + clip.indices * 2 + clip.bytes;
    if (signal.aborted || start >= data.byteLength || !clip.frames || !clip.duration) return;
    const image = await createImageBitmap(new Blob([new Uint8Array(data, start)], { type: "image/png" }),
      { premultiplyAlpha: "none", colorSpaceConversion: "none" });
    try {
      if (!signal.aborted) {
        renderer.upload(data, image, clip);
        schedule();
      }
    } finally {
      image.close();
    }
  }

  function schedule() {
    if (!frame) frame = requestAnimationFrame(draw);
  }

  function draw(now) {
    frame = 0;
    if (now - lastDraw < 1000 / 30 - 1) {
      schedule();
      return;
    }
    lastDraw = now;
    const ready = [];
    for (const slot of visible) {
      const clip = clips.get(slot.url);
      if (!clip?.draw) continue;
      if (!slot.ctx) {
        const canvas = document.createElement("canvas");
        const scale = slot.closest(".encounter-card") ? 1 : 0.6;
        canvas.width = Math.round(clip.width * scale);
        canvas.height = Math.round(clip.height * scale);
        canvas.setAttribute("aria-hidden", "true");
        slot.ctx = canvas.getContext("2d");
        if (!slot.ctx) continue;
        slot.ctx.globalCompositeOperation = "copy";
        slot.append(canvas);
        slot.classList.add("playing");
      }
      ready.push(slot);
    }
    if (ready.length) {
      renderer.paint(ready, now / 1000);
      schedule();
    }
  }

  function sync() {
    const active = visible.size && !motion.matches && !document.hidden;
    if (active && renderer === undefined) renderer = createRenderer();
    const needed = new Set();
    for (const slot of visible) {
      if (active && renderer) needed.add(slot.url);
      else slot.stop();
    }
    for (const [url, clip] of clips) {
      if (needed.has(url)) continue;
      clip.controller.abort();
      clip.release?.();
      clips.delete(url);
    }
    for (const url of needed) {
      if (clips.has(url)) continue;
      const clip = { controller: new AbortController() };
      clips.set(url, clip);
      // The original <img> stays visible if the clip or WebGL is unavailable.
      load(url, clip).catch(() => {});
    }
    if (!needed.size) {
      cancelAnimationFrame(frame);
      frame = 0;
    }
  }

  const observer = new IntersectionObserver(entries => {
    for (const { target, isIntersecting } of entries) {
      if (isIntersecting && target.isConnected) {
        target.url = target.querySelector("img").src;
        visible.add(target);
      } else {
        visible.delete(target);
        target.stop();
      }
    }
    sync();
  });
  motion.addEventListener("change", sync);
  document.addEventListener("visibilitychange", sync);
  customElements.define("dd-monster", class extends HTMLElement {
    connectedCallback() {
      // Stagger identical enemies without restarting on map updates.
      this.phase = Number(this.dataset.phase || 0) * 0.173;
      observer.observe(this);
    }
    disconnectedCallback() {
      observer.unobserve(this);
      this.stop();
      if (visible.delete(this)) sync();
    }
    stop() {
      this.ctx?.canvas.remove();
      this.ctx = null;
      this.classList.remove("playing");
    }
  });
})();
