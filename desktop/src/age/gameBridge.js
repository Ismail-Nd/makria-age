/**
 * AGE's Build view, inside the game's own page. web_game.rs adds this module when the
 * Play view loads the game. It needs window.AGE_GAME (docs/WEB_GAMES.md) and only
 * listens to the window that frames it. It changes nothing in the game's files.
 */
const TYPE = "age:build";
const send = (event, data = {}) =>
  parent.postMessage({ type: TYPE, event, ...data }, "*");
const round = (vector) => vector.toArray().map((n) => +n.toFixed(2));

let build;

async function three(game) {
  if (game.THREE) return game.THREE;
  return import("three");
}

async function waitForGame() {
  for (let i = 0; i < 100; i++) {
    const game = window.AGE_GAME;
    if (game?.scene && game.camera && game.renderer) return game;
    await new Promise((done) => setTimeout(done, 100));
  }
}

function visible(object) {
  for (let o = object; o; o = o.parent) if (!o.visible) return false;
  return true;
}

/** Glows and other see-through effects should not get in the way of a click. */
function solid(object) {
  const material = [object.material].flat()[0];
  return object.isMesh && !(material?.transparent && !material.depthWrite);
}

/** The object and its parents, outermost first, without the scene. */
function chain(object) {
  const list = [];
  for (let o = object; o?.parent; o = o.parent) list.unshift(o);
  return list;
}

const label = (object) => object.name || object.type;

function start(game, THREE, { pose, selected, focus }) {
  const { scene, renderer } = game;
  const canvas = renderer.domElement;
  const camera = new THREE.PerspectiveCamera(
    game.camera.fov || 55,
    1,
    0.05,
    5000,
  );
  camera.rotation.order = "YXZ";
  scene.updateMatrixWorld(true);
  if (pose) {
    camera.position.fromArray(pose.position);
    camera.rotation.set(pose.pitch, pose.yaw, 0);
  } else {
    game.camera.getWorldPosition(camera.position);
    camera.quaternion.copy(
      game.camera.getWorldQuaternion(new THREE.Quaternion()),
    );
    camera.rotation.z = 0;
  }
  const anchor = () =>
    game.player?.getWorldPosition(new THREE.Vector3()) ?? new THREE.Vector3();
  // The game's own camera distance tells how big its world is.
  const scale = THREE.MathUtils.clamp(
    game.camera.getWorldPosition(new THREE.Vector3()).distanceTo(anchor()),
    1,
    200,
  );

  const outline = new THREE.LineSegments(
    new THREE.EdgesGeometry(new THREE.BoxGeometry()),
    // AGE's accent: T3's primary, oklch(0.571 0.21 264).
    new THREE.LineBasicMaterial({
      color: 0x3067ea,
      depthTest: false,
      toneMapped: false,
      fog: false,
    }),
  );
  const halo = outline.clone();
  halo.material = outline.material.clone();
  halo.material.color.set(0xffffff);
  halo.scale.setScalar(1.02);
  outline.add(halo);
  outline.visible = false;
  const overlay = new THREE.Scene();
  overlay.add(outline);

  const shield = document.createElement("div");
  shield.dataset.age = "";
  shield.tabIndex = -1;
  shield.style.cssText =
    "position:fixed;inset:0;z-index:2147483647;cursor:grab;outline:0;touch-action:none";
  // The game's own menus and counters would cover the world.
  const hidden = [...document.body.children]
    .filter(
      (node) =>
        !node.contains(canvas) && node.style && node.tagName !== "SCRIPT",
    )
    .map((node) => [node, node.style.visibility]);
  hidden.forEach(([node]) => (node.style.visibility = "hidden"));
  document.body.append(shield);
  // After a restart the person may be typing in AGE.
  if (focus) shield.focus();

  const listeners = new AbortController();
  const on = (target, type, run, capture = false) =>
    target.addEventListener(type, run, {
      signal: listeners.signal,
      capture,
      passive: false,
    });
  const keys = new Set();
  const box = new THREE.Box3();
  let hit;
  let level = 0;
  let moved = 0;
  let drag;

  function measure() {
    const path = chain(hit.object);
    const target = path[level];
    box.makeEmpty();
    if (target === hit.object && hit.instance !== undefined) {
      const matrix = new THREE.Matrix4();
      target.getMatrixAt(hit.instance, matrix);
      target.geometry.computeBoundingBox();
      box
        .copy(target.geometry.boundingBox)
        .applyMatrix4(matrix)
        .applyMatrix4(target.matrixWorld);
    } else {
      // Skip glows and hidden parts, which would make the box far too big.
      const part = new THREE.Box3();
      target.traverse((object) => {
        if (!solid(object) || !visible(object)) return;
        const shape = object.isInstancedMesh ? object : object.geometry;
        shape.computeBoundingBox();
        box.union(
          part.copy(shape.boundingBox).applyMatrix4(object.matrixWorld),
        );
      });
      if (box.isEmpty()) box.setFromObject(target);
    }
    return { path, target };
  }
  function show() {
    if (!hit) {
      outline.visible = false;
      return send("selected", { selected: null });
    }
    const { path, target } = measure();
    const size = box.getSize(new THREE.Vector3());
    const center = box.getCenter(new THREE.Vector3());
    outline.visible = !box.isEmpty() && !box.containsPoint(camera.position);
    outline.position.copy(center);
    outline.scale.copy(size).addScalar(0.02);
    const one = target === hit.object && hit.instance !== undefined;
    send("selected", {
      selected: {
        path: path.map(label),
        level,
        kind: target.type,
        position: round(center),
        size: round(size),
        copy: one ? hit.instance : null,
        copies: one ? target.count : null,
      },
    });
  }
  function pick(x, y) {
    const rect = canvas.getBoundingClientRect();
    const pointer = new THREE.Vector2(
      ((x - rect.left) / rect.width) * 2 - 1,
      1 - ((y - rect.top) / rect.height) * 2,
    );
    const ray = new THREE.Raycaster();
    ray.setFromCamera(pointer, camera);
    const found = ray
      .intersectObject(scene, true)
      .find(({ object }) => solid(object) && visible(object));
    hit = found && { object: found.object, instance: found.instanceId };
    // Start with the whole thing, such as a lantern, rather than one of its parts.
    level = hit
      ? Math.max(
          0,
          chain(hit.object).findIndex((o) => o.name),
        )
      : 0;
    show();
  }
  /** Find the same object again after the game reloads. */
  function restore({ path, level: depth, copy }) {
    scene.traverse((object) => {
      if (hit || object === scene) return;
      const names = chain(object).map(label);
      if (
        names.length === path.length &&
        names.every((name, i) => name === path[i])
      )
        hit = {
          object,
          instance: copy !== null && copy < object.count ? copy : undefined,
        };
    });
    level = depth;
    show();
  }
  function look(from, at) {
    camera.position.copy(from);
    camera.lookAt(at);
    moved = 1;
  }
  const actions = {
    above() {
      const at = hit && outline.visible ? outline.position.clone() : anchor();
      look(at.clone().add(new THREE.Vector3(0, scale * 3.4, scale * 1.6)), at);
    },
    focus() {
      if (!hit || !outline.visible) return;
      const back = camera.getWorldDirection(new THREE.Vector3()).negate();
      const away = Math.max(
        box.getSize(new THREE.Vector3()).length() * 1.7,
        scale * 0.2,
      );
      look(
        outline.position.clone().addScaledVector(back, away),
        outline.position,
      );
    },
    level({ level: next }) {
      if (!hit) return;
      level = THREE.MathUtils.clamp(next | 0, 0, chain(hit.object).length - 1);
      show();
    },
    clear() {
      hit = undefined;
      show();
    },
  };

  on(shield, "pointerdown", (e) => {
    shield.focus();
    shield.setPointerCapture(e.pointerId);
    drag = { x: e.clientX, y: e.clientY, far: 0 };
  });
  on(shield, "pointermove", (e) => {
    if (!drag) return;
    const dx = e.clientX - drag.x;
    const dy = e.clientY - drag.y;
    drag.far += Math.abs(dx) + Math.abs(dy);
    drag.x = e.clientX;
    drag.y = e.clientY;
    if (drag.far < 5) return;
    camera.rotation.y += dx * 0.004;
    camera.rotation.x = THREE.MathUtils.clamp(
      camera.rotation.x + dy * 0.004,
      -1.55,
      1.55,
    );
    moved = 1;
  });
  on(shield, "pointerup", (e) => {
    if (drag && drag.far < 5) pick(e.clientX, e.clientY);
    drag = undefined;
  });
  on(shield, "pointercancel", () => (drag = undefined));
  on(shield, "wheel", (e) => {
    e.preventDefault();
    camera.translateZ(
      THREE.MathUtils.clamp(e.deltaY, -120, 120) * scale * 0.0015,
    );
    moved = 1;
  });
  // Runs before the game's own listeners, so it does not react to these keys.
  on(
    window,
    "keydown",
    (e) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      e.stopImmediatePropagation();
      if (e.code !== "Tab") e.preventDefault();
      keys.add(e.code);
      if (e.repeat) return;
      if (e.code === "KeyF") actions.focus();
      if (e.code === "KeyT") actions.above();
      if (e.code === "Escape") actions.clear();
    },
    true,
  );
  on(
    window,
    "keyup",
    (e) => {
      e.stopImmediatePropagation();
      keys.delete(e.code);
    },
    true,
  );
  on(window, "blur", () => keys.clear());

  const size = new THREE.Vector2();
  const step = new THREE.Vector3();
  const down = (...codes) => codes.some((code) => keys.has(code));
  let previous = performance.now();
  let frame = 0;
  function draw(now) {
    frame = requestAnimationFrame(draw);
    const dt = Math.min((now - previous) / 1000, 0.1);
    previous = now;
    step.set(
      down("KeyD", "ArrowRight") - down("KeyA", "ArrowLeft"),
      down("KeyE") - down("KeyQ"),
      down("KeyS", "ArrowDown") - down("KeyW", "ArrowUp"),
    );
    if (step.lengthSq()) {
      const speed = scale * (down("ShiftLeft", "ShiftRight") ? 3 : 1);
      step.normalize().multiplyScalar(speed * dt);
      camera.position.y += step.y;
      camera.translateX(step.x);
      camera.translateZ(step.z);
      moved = 1;
    } else if (moved && !drag) {
      moved = 0;
      send("pose", {
        pose: {
          position: camera.position.toArray(),
          yaw: camera.rotation.y,
          pitch: camera.rotation.x,
        },
      });
    }
    renderer.getSize(size);
    camera.aspect = size.x / Math.max(1, size.y);
    camera.updateProjectionMatrix();
    renderer.setRenderTarget(null);
    renderer.setViewport(0, 0, size.x, size.y);
    renderer.render(scene, camera);
    if (outline.visible) {
      const clear = renderer.autoClear;
      renderer.autoClear = false;
      renderer.render(overlay, camera);
      renderer.autoClear = clear;
    }
  }
  frame = requestAnimationFrame(draw);
  if (selected) restore(selected);
  send("ready");
  return {
    actions,
    stop() {
      cancelAnimationFrame(frame);
      listeners.abort();
      shield.remove();
      hidden.forEach(([node, value]) => (node.style.visibility = value));
      outline.geometry.dispose();
      outline.material.dispose();
      halo.material.dispose();
      game.resume?.();
      canvas.focus();
    },
  };
}

// Only the latest request counts, so leaving while the game loads is safe.
let request = 0;
async function enter(options) {
  const mine = ++request;
  const game = await waitForGame();
  if (mine !== request) return;
  if (!game) return send("unavailable");
  let THREE;
  try {
    THREE = await three(game);
  } catch {
    if (mine === request) send("unavailable");
    return;
  }
  if (mine !== request) return;
  build?.stop();
  game.pause?.();
  build = start(game, THREE, options);
}

addEventListener("message", (e) => {
  if (parent === window || e.source !== parent || e.data?.type !== TYPE) return;
  const { action } = e.data;
  if (action === "enter") void enter(e.data);
  else if (action === "leave") {
    request++;
    build?.stop();
    build = undefined;
  } else if (build && Object.hasOwn(build.actions, action))
    build.actions[action](e.data);
});
