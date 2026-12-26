// A 3.5-inch hard drive, modelled in code. One unit is about a centimetre.
// `set(s)` poses the whole scene for a scroll position: 0 is the opening view,
// 1 writing, 2 reading back, 3 the closed drive with its report.
import {
  CanvasTexture, CylinderGeometry, DirectionalLight, ExtrudeGeometry, Group, MathUtils, Mesh,
  MeshBasicMaterial, MeshStandardMaterial, NeutralToneMapping, Path, PerspectiveCamera, PlaneGeometry, PMREMGenerator, RingGeometry, Scene,
  Shape, SRGBColorSpace, Vector3, WebGLRenderer, type BufferGeometry, type Material,
} from "three";
import { RoomEnvironment } from "three/examples/jsm/environments/RoomEnvironment.js";

const { clamp, lerp, smoothstep } = MathUtils;
const OUTER = 4.5, INNER = 1.55;
const SPINDLE = new Vector3(0, 0, -2.1), PIVOT = new Vector3(2.7, 0, 3.9), ARM = 5.6;

function slab(w: number, d: number, r: number) {
  const s = new Shape(), x = w / 2, y = d / 2;
  s.moveTo(-x + r, -y); s.lineTo(x - r, -y); s.quadraticCurveTo(x, -y, x, -y + r);
  s.lineTo(x, y - r); s.quadraticCurveTo(x, y, x - r, y);
  s.lineTo(-x + r, y); s.quadraticCurveTo(-x, y, -x, y - r);
  s.lineTo(-x, -y + r); s.quadraticCurveTo(-x, -y, -x + r, -y);
  return s;
}
/** Extrudes downwards from y = 0, with the outline lying flat. */
function block(shape: Shape, depth: number, bevel = 0.06) {
  const g = new ExtrudeGeometry(shape, { depth, bevelEnabled: bevel > 0, bevelSize: bevel, bevelThickness: bevel, bevelSegments: 3, curveSegments: 40 });
  return g.rotateX(Math.PI / 2);
}

function label() {
  const c = document.createElement("canvas");
  c.width = 1024; c.height = 1300;
  const g = c.getContext("2d")!;
  const write = (t: string, x: number, y: number, weight: number, px: number, color: string) => {
    g.font = `${weight} ${px}px "Archivo Variable", sans-serif`;
    g.fillStyle = color;
    g.fillText(t, x, y);
  };
  g.fillStyle = "#fff"; g.fillRect(0, 0, 1024, 1300);
  g.fillStyle = "#f0502a"; g.fillRect(0, 0, 1024, 430);
  write("Lastwrite report", 66, 100, 560, 46, "#17130f");
  write("Erased", 60, 300, 720, 190, "#17130f");
  [["Method", "1 pass, zeros"], ["Written", "2 TB"], ["Read back", "2 TB"], ["Wrong bytes", "0"], ["Signature", "Ed25519"]].forEach(([k, v], i) => {
    const y = 560 + i * 122;
    write(k, 66, y, 480, 48, "#5e5751");
    write(v, 420, y, 660, 48, "#17130f");
    g.fillStyle = "#dcd8d4"; g.fillRect(66, y + 36, 892, 3);
  });
  write("Example", 66, 1210, 480, 38, "#5e5751");
  const t = new CanvasTexture(c);
  t.colorSpace = SRGBColorSpace;
  t.anisotropy = 8;
  return t;
}
function shadow() {
  const c = document.createElement("canvas");
  c.width = c.height = 256;
  const g = c.getContext("2d")!, r = g.createRadialGradient(128, 128, 20, 128, 128, 128);
  r.addColorStop(0, "rgba(23,15,10,.6)"); r.addColorStop(0.55, "rgba(23,15,10,.28)"); r.addColorStop(1, "rgba(23,15,10,0)");
  g.fillStyle = r; g.fillRect(0, 0, 256, 256);
  return new CanvasTexture(c);
}

export function createDrive(host: HTMLElement, still: boolean) {
  const renderer = new WebGLRenderer({ antialias: true, alpha: true, powerPreference: "high-performance" });
  renderer.toneMapping = NeutralToneMapping;
  const scene = new Scene(), camera = new PerspectiveCamera(30, 1, 1, 100);
  scene.environment = new PMREMGenerator(renderer).fromScene(new RoomEnvironment(), 0.03).texture;
  scene.environmentIntensity = 0.62;
  const sun = new DirectionalLight(0xffffff, 1.6);
  sun.position.set(-6, 12, 4);
  const drive = new Group();
  scene.add(sun, drive);

  const add = (g: BufferGeometry, m: Material, parent: Group = drive, x = 0, y = 0, z = 0) => {
    const mesh = new Mesh(g, m);
    mesh.position.set(x, y, z);
    parent.add(mesh);
    return mesh;
  };
  const metal = (color: number, roughness: number) => new MeshStandardMaterial({ color, roughness, metalness: 1 });
  const cast = metal(0x8d8b89, 0.52), steel = metal(0xd9d6d2, 0.28);
  const dark = new MeshStandardMaterial({ color: 0x1c1816, roughness: 0.6, metalness: 0.4 });
  const oxide = new MeshStandardMaterial({ color: 0xf0502a, roughness: 0.45 });

  // Body: a frame with a keyhole-shaped opening, on a floor
  const frame = slab(10.1, 14.6, 0.45), hole = new Path();
  const R = 4.78, half = 4.35, cut = Math.asin(Math.sqrt(R * R - half * half) / R);
  hole.moveTo(-half, 6.75);
  hole.lineTo(-half, SPINDLE.z + Math.sqrt(R * R - half * half));
  hole.absarc(SPINDLE.x, SPINDLE.z, R, Math.PI - cut, Math.PI * 2 + cut, false);
  hole.lineTo(half, 6.75);
  hole.closePath();
  frame.holes.push(hole);
  add(block(frame, 1.75), cast);
  add(block(slab(10.1, 14.6, 0.45), 0.35), cast, drive, 0, -1.72, 0);
  add(new PlaneGeometry(9.4, 13.8).rotateX(-Math.PI / 2), dark, drive, 0, -1.64, 0);
  for (const [x, z] of [[-4.6, -6.85], [4.6, -6.85], [-4.72, 1.6], [4.72, 1.6], [-4.7, 6.9], [4.7, 6.9]]) {
    add(new CylinderGeometry(0.2, 0.2, 0.1, 24), dark, drive, x, 0.08, z);
  }

  // Platters. The recorded data is drawn by the shader, so the wipe can follow the head
  const wipe = { value: OUTER + 1 }, check = { value: OUTER + 1 };
  const coated = metal(0xf3eee9, 0.16);
  const f = (n: number) => n.toFixed(2);
  coated.onBeforeCompile = (s) => {
    Object.assign(s.uniforms, { uWipe: wipe, uCheck: check });
    s.vertexShader = s.vertexShader
      .replace("#include <common>", "#include <common>\nvarying vec2 vFlat;")
      .replace("#include <begin_vertex>", "#include <begin_vertex>\nvFlat = position.xz;");
    s.fragmentShader = s.fragmentShader
      .replace("#include <common>", `#include <common>
        varying vec2 vFlat; uniform float uWipe; uniform float uCheck;
        float hash(vec2 p) { p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }`)
      .replace("#include <color_fragment>", `#include <color_fragment>
        float rad = length(vFlat), ang = atan(vFlat.y, vFlat.x) / 6.28318 + .5;
        float area = step(${f(INNER)}, rad) * step(rad, ${f(OUTER)});
        float t = rad * 8.0, tr = floor(t), edge = fwidth(t);
        float inTrack = smoothstep(.16 - edge, .16 + edge, fract(t)) * (1. - smoothstep(.84 - edge, .84 + edge, fract(t)));
        float data = step(.34, hash(vec2(tr, floor(ang * floor(tr * 3.2))))) * inTrack * step(rad, uWipe) * area;
        float line = (1. - smoothstep(.04, .04 + edge, abs(fract(t) - .5))) * step(uCheck, rad) * area;
        float mark = max(data, line * .8);
        float at = uCheck < ${f(OUTER)} ? uCheck : uWipe;
        float hot = (1. - smoothstep(0., .09, abs(rad - at))) * step(${f(INNER + 0.05)}, at) * step(at, ${f(OUTER)});
        diffuseColor.rgb = mix(diffuseColor.rgb, vec3(.012, .008, .006), mark);
        diffuseColor.rgb = mix(diffuseColor.rgb, vec3(.87, .08, .02), hot);
        mark = max(mark, hot);`)
      .replace("#include <metalnessmap_fragment>", "#include <metalnessmap_fragment>\nmetalnessFactor *= 1. - mark;")
      .replace("#include <roughnessmap_fragment>", "#include <roughnessmap_fragment>\nroughnessFactor = mix(roughnessFactor, .55, mark);");
  };
  const stack = new Group();
  stack.position.copy(SPINDLE);
  drive.add(stack);
  add(new CylinderGeometry(4.6, 4.6, 0.09, 128), coated, stack, 0, -0.42, 0);
  add(new CylinderGeometry(4.6, 4.6, 0.09, 96), metal(0xc9c4bf, 0.2), stack, 0, -1.0, 0);
  add(new CylinderGeometry(1.3, 1.3, 1.2, 64), steel, stack, 0, -0.85, 0);
  add(new CylinderGeometry(1.36, 1.36, 0.12, 64), steel, stack, 0, -0.3, 0);
  add(new RingGeometry(0.42, 0.5, 48).rotateX(-Math.PI / 2), dark, stack, 0, -0.235, 0);
  for (let i = 0; i < 6; i++) {
    const a = (i / 6) * Math.PI * 2;
    add(new CylinderGeometry(0.15, 0.15, 0.06, 20), dark, stack, Math.cos(a) * 0.9, -0.22, Math.sin(a) * 0.9);
  }

  // Actuator arm, pointing along -z from its pivot
  const arm = new Group();
  arm.position.copy(PIVOT);
  drive.add(arm);
  const beam = new Shape(), slot = new Path();
  beam.moveTo(-0.62, 0.3); beam.lineTo(-0.13, -ARM + 0.2); beam.lineTo(0.13, -ARM + 0.2); beam.lineTo(0.62, 0.3); beam.closePath();
  slot.moveTo(-0.24, -0.95); slot.lineTo(0.24, -0.95); slot.lineTo(0.09, -3.6); slot.lineTo(-0.09, -3.6); slot.closePath();
  beam.holes.push(slot);
  add(block(beam, 0.08, 0.02), steel, arm, 0, -0.2, 0);
  add(new CylinderGeometry(0.72, 0.72, 0.9, 48), steel, arm, 0, -0.55, 0);
  add(new CylinderGeometry(0.34, 0.34, 0.1, 32), dark, arm, 0, -0.08, 0);
  const coil = new Shape();
  coil.moveTo(-0.5, 0.3); coil.lineTo(-1.25, 1.9); coil.quadraticCurveTo(0, 2.45, 1.25, 1.9); coil.lineTo(0.5, 0.3); coil.closePath();
  add(block(coil, 0.14, 0.03), new MeshStandardMaterial({ color: 0xb8622f, roughness: 0.35, metalness: 0.9 }), arm, 0, -0.42, 0);
  add(block(slab(0.34, 0.5, 0.05), 0.09, 0.02), oxide, arm, 0, -0.24, -ARM + 0.1);
  add(block(slab(4.6, 2.3, 0.5), 0.2, 0.04), cast, drive, 1.2, -1.0, 5.35);

  // Turns the arm so its head sits `r` from the centre of the platter
  const toCentre = Math.atan2(PIVOT.x - SPINDLE.x, PIVOT.z - SPINDLE.z), D = PIVOT.distanceTo(SPINDLE);
  const reach = (r: number) => (arm.rotation.y = toCentre - Math.acos(clamp((ARM * ARM + D * D - r * r) / (2 * ARM * D), -1, 1)));

  // Lid, with the report as its label
  const lid = new Group();
  drive.add(lid);
  add(block(slab(10.1, 14.6, 0.45), 0.12, 0.05), metal(0xbab7b3, 0.34), lid);
  add(block(slab(8.6, 12.6, 0.8), 0.05, 0.05), metal(0xcac7c3, 0.3), lid, 0, 0.13, 0);
  add(new PlaneGeometry(7.6, 9.65).rotateX(-Math.PI / 2), new MeshBasicMaterial({ map: label(), toneMapped: false }), lid, 0, 0.2, 0);
  const shade = add(
    new PlaneGeometry(22, 27).rotateX(-Math.PI / 2),
    new MeshBasicMaterial({ map: shadow(), transparent: true, depthWrite: false }), drive, 0.6, -2.9, 0.8);

  // Camera for each of the four stops: angle around, angle from above, distance
  const stops = [[0.66, 0.86, 33], [0.2, 0.26, 32], [-0.34, 0.52, 31], [0.42, 0.66, 32]];
  let spin = 0, wide = true;

  function set(s: number, dt: number) {
    const w = clamp((s - 0.4) / 0.75, 0, 1), c = clamp((s - 1.4) / 0.75, 0, 1);
    wipe.value = w === 0 ? OUTER + 1 : w === 1 ? 0 : lerp(OUTER, INNER, w);
    check.value = c === 0 ? OUTER + 1 : lerp(OUTER, INNER, c);
    // The head goes back out between the two sweeps, and out again to park
    const swept = c > 0 ? c : w, out = c > 0 ? smoothstep(s, 2.17, 2.35) : smoothstep(s, 1.18, 1.38);
    reach(lerp(lerp(OUTER, INNER, swept), OUTER, out));

    const shut = smoothstep(s, 2.3, 2.95), away = 1 - smoothstep(s, 2.1, 2.45);
    lid.visible = away < 0.99;
    lid.position.set(lerp(-1.2, 0, shut) - away * 16, lerp(4.6, 0.14, shut) + away * 5, lerp(-2.4, 0, shut) - away * 9);
    lid.rotation.set(lerp(0.34, 0, shut), lerp(0.16, 0, shut), lerp(0.2, 0, shut) + away * 0.7);

    if (!still) spin -= dt * 0.55 * (1 - shut);
    stack.rotation.y = spin;
    drive.position.y = still ? 0 : Math.sin(performance.now() / 1700) * 0.12;
    shade.position.y = -2.9 - drive.position.y;

    const i = Math.min(2, Math.floor(s)), k = smoothstep(s - i, 0.1, 0.9);
    const [az, el, base] = stops[i].map((v, n) => lerp(v, stops[i + 1][n], k));
    // Step back where the space left for the drive is narrow
    const room = wide ? camera.aspect * 0.55 : camera.aspect * 1.5;
    const d = base * Math.max(1, 0.95 / room) * (wide ? 1 : 1.42);
    camera.position.set(Math.sin(az) * Math.sin(el) * d, Math.cos(el) * d, Math.cos(az) * Math.sin(el) * d);
    camera.lookAt(0, -0.6, 0);
    renderer.render(scene, camera);
  }

  function resize() {
    const w = host.clientWidth, h = host.clientHeight;
    wide = w > 860;
    renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
    renderer.setSize(w, h, false);
    camera.aspect = w / h;
    // Leaves the left of a wide screen, or the bottom of a tall one, to the words
    if (wide) camera.setViewOffset(w, h, -w * 0.225, 0, w, h);
    else camera.setViewOffset(w, h, 0, h * 0.215, w, h);
    camera.updateProjectionMatrix();
  }
  resize();
  host.append(renderer.domElement);
  return { set, resize };
}
