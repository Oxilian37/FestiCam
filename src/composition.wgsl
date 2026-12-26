struct Coin {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn plein_ecran(@builtin(vertex_index) i: u32) -> Coin {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return Coin(vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0), uv);
}

@group(0) @binding(0) var filtre: sampler;
@group(0) @binding(1) var plan_y: texture_2d<f32>;
@group(0) @binding(2) var plan_u: texture_2d<f32>;
@group(0) @binding(3) var plan_v: texture_2d<f32>;

// BT.709, plage réduite.
@fragment
fn convertir(coin: Coin) -> @location(0) vec4f {
    let y = (textureSample(plan_y, filtre, coin.uv).r * 255.0 - 16.0) / 219.0;
    let u = (textureSample(plan_u, filtre, coin.uv).r * 255.0 - 128.0) / 224.0;
    let v = (textureSample(plan_v, filtre, coin.uv).r * 255.0 - 128.0) / 224.0;
    let rgb = vec3f(y + 1.5748 * v, y - 0.1873 * u - 0.4681 * v, y + 1.8556 * u);
    return vec4f(clamp(rgb, vec3f(0.0), vec3f(1.0)), 1.0);
}

struct Melange {
    // Échelle horizontale, échelle verticale, présence, avancement.
    arrivante: vec4f,
    // Échelle horizontale, échelle verticale, présence, genre de transition.
    sortante: vec4f,
}

@group(0) @binding(1) var image_arrivante: texture_2d<f32>;
@group(0) @binding(2) var image_sortante: texture_2d<f32>;
@group(0) @binding(3) var<uniform> melange: Melange;

fn placer(image: texture_2d<f32>, place: vec4f, position: vec2f) -> vec3f {
    let uv = (position - 0.5) * place.xy + 0.5;
    let dedans = all(uv >= vec2f(0.0)) && all(uv <= vec2f(1.0));
    let couleur = textureSampleLevel(image, filtre, uv, 0.0).rgb;
    return select(vec3f(0.0), couleur, dedans && place.z > 0.5);
}

@fragment
fn melanger(coin: Coin) -> @location(0) vec4f {
    let arrivante = placer(image_arrivante, melange.arrivante, coin.uv);
    let sortante = placer(image_sortante, melange.sortante, coin.uv);
    let t = melange.arrivante.w;
    let genre = i32(melange.sortante.w);
    var couleur = arrivante;
    if genre == 1 {
        couleur = mix(sortante, arrivante, t);
    } else if genre == 2 {
        couleur = select(arrivante * (2.0 * t - 1.0), sortante * (1.0 - 2.0 * t), t < 0.5);
    } else if genre == 3 {
        couleur = select(sortante, arrivante, coin.uv.x < t);
    }
    return vec4f(couleur, 1.0);
}

@group(0) @binding(1) var image_finale: texture_2d<f32>;

@fragment
fn copier(coin: Coin) -> @location(0) vec4f {
    return vec4f(textureSample(image_finale, filtre, coin.uv).rgb, 1.0);
}
