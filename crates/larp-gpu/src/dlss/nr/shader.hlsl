// DLSS 5 neural rendering's own passes (`crate::dlss::nr`), compiled on demand
// like the sharpener's (`cs_5_1`).
//
// The model is shown an 8-bit, display-encoded picture at its working size:
// the "proxy". The encode pass makes it from the title's picture: an SDR
// picture as it is (or smaller), an HDR10 picture (PQ, BT.2020) brought to
// linear BT.709 relative to the paper white and pressed into [0, 1) by one
// hue-keeping scalar (x / sqrt(x^2 + 1) on the peak channel: midtones stay
// nearly as they are, the paper white lands at 0.71, nothing clips).
//
// The resolve pass lays the model's answer on the title's picture at its
// own size, per channel, in linear light:
//
//     result = (original + K) * (given + K) / (shown + K) - K
//
// with `shown` what the model was shown and `given` what it gave (both
// enlarged where it worked smaller). Where the picture is what the model
// was shown, that is the model's own answer; where the picture is finer
// (the model worked smaller) or brighter (an HDR highlight the proxy
// pressed down), the model's change is carried over as a ratio, which an
// 8-bit step of the proxy cannot blow up. Near black it is the change
// itself.

cbuffer Params : register(b0) {
    uint g_mode;            // 0 encode, 1 resolve, 2 cross-vendor compute NR
    uint g_hdr;             // the picture is HDR10: PQ over BT.2020
    uint g_src_srgb;        // the picture's view decodes sRGB itself
    uint g_same_size;       // the model works at the picture's size
    uint g_src_w;
    uint g_src_h;
    uint g_work_w;
    uint g_work_h;
    float g_white;          // HDR10: the nits that are 1.0 (paper white)
    float g_max_ratio;      // HDR10: the most a pixel's light is raised
    float g_intensity;      // overall neural-style strength (0.0 .. 1.5)
    uint g_style;           // 0 Natural, 1 Photoreal, 2 Cinematic, 3 Vivid
    float g_local_structure;// edge-preserving micro-structure strength (0.0 .. 1.5)
    float g_local_tone;     // local dynamic tone contrast (-0.5 .. 1.0)
    float g_skin_protect;   // YCbCr skin smoothness preservation (0.0 .. 1.0)
    float g_pad0;
};

Texture2D<float4> g_src : register(t0);   // the title's picture
Texture2D<float4> g_proxy : register(t1); // resolve: what the model was shown
Texture2D<float4> g_model : register(t2); // resolve: what the model gave
RWTexture2D<float4> g_dst : register(u0); // encode: the proxy. resolve: the picture
SamplerState g_linear : register(s0);

static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

// Where the resolve goes from a change (below) to a ratio (above), in
// linear light with white (SDR) or the paper white (HDR10) at 1.
static const float K = 0.05;

float3 finite_or_zero(float3 v) {
    return float3(isfinite(v.x) ? v.x : 0.0, isfinite(v.y) ? v.y : 0.0, isfinite(v.z) ? v.z : 0.0);
}

float3 srgb_to_linear(float3 v) {
    v = saturate(v);
    return lerp(v / 12.92, pow((v + 0.055) / 1.055, 2.4), step(0.04045, v));
}

float3 linear_to_srgb(float3 v) {
    v = saturate(v);
    return lerp(v * 12.92, 1.055 * pow(max(v, 1e-8), 1.0 / 2.4) - 0.055, step(0.0031308, v));
}

// SMPTE ST 2084.
static const float PQ_M1 = 0.1593017578125;
static const float PQ_M2 = 78.84375;
static const float PQ_C1 = 0.8359375;
static const float PQ_C2 = 18.8515625;
static const float PQ_C3 = 18.6875;

float3 pq_to_nits(float3 e) {
    float3 p = pow(saturate(e), 1.0 / PQ_M2);
    return 10000.0 * pow(max(p - PQ_C1, 0.0) / max(PQ_C2 - PQ_C3 * p, 1e-6), 1.0 / PQ_M1);
}

float3 nits_to_pq(float3 nits) {
    float3 y = pow(saturate(nits / 10000.0), PQ_M1);
    return pow((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y), PQ_M2);
}

float3 bt2020_to_bt709(float3 c) {
    return float3(
        dot(c, float3(1.6604910, -0.5876411, -0.0728499)),
        dot(c, float3(-0.1245505, 1.1328999, -0.0083494)),
        dot(c, float3(-0.0181508, -0.1005789, 1.1187297)));
}

float3 bt709_to_bt2020(float3 c) {
    return float3(
        dot(c, float3(0.6274040, 0.3292820, 0.0433136)),
        dot(c, float3(0.0690970, 0.9195400, 0.0113612)),
        dot(c, float3(0.0163916, 0.0880132, 0.8955950)));
}

// The picture's value as linear light: SDR in [0, 1], HDR10 in BT.709
// with the paper white at 1 (below zero outside BT.709).
float3 decode(float3 c) {
    if (g_hdr != 0) {
        return finite_or_zero(bt2020_to_bt709(pq_to_nits(c)) / max(g_white, 1.0));
    }
    return g_src_srgb != 0 ? saturate(c) : srgb_to_linear(c);
}

// The inverse of `decode`, in what the picture stores.
float3 encode(float3 lin) {
    if (g_hdr != 0) {
        return nits_to_pq(max(bt709_to_bt2020(lin), 0.0) * max(g_white, 1.0));
    }
    return linear_to_srgb(lin);
}

// Linear light into the proxy's range: one scalar on the peak channel, so
// no hue moves and no channel clips.
float3 to_proxy(float3 lin) {
    lin = max(lin, 0.0);
    if (g_hdr == 0) {
        return saturate(lin);
    }
    float m = max(lin.r, max(lin.g, lin.b));
    return m > 1e-6 ? lin * rsqrt(m * m + 1.0) : lin;
}

float4 load_src(int2 at) {
    int2 q = clamp(at, int2(0, 0), int2((int)g_src_w - 1, (int)g_src_h - 1));
    return g_src.Load(int3(q, 0));
}

void encode_pass(uint2 tid) {
    if (tid.x >= g_work_w || tid.y >= g_work_h) {
        return;
    }
    // Four taps across the pixel's footprint in the picture, averaged in
    // the proxy's linear light; at the same size all four are the pixel.
    float2 span = float2((float)g_src_w / (float)g_work_w, (float)g_src_h / (float)g_work_h);
    float2 centre = (float2(tid) + 0.5) * span;
    float3 sum = float3(0.0, 0.0, 0.0);
    [unroll] for (int i = 0; i < 4; ++i) {
        float2 offset = float2((i & 1) != 0 ? 0.25 : -0.25, (i & 2) != 0 ? 0.25 : -0.25) * span;
        int2 at = int2(floor(centre + offset));
        sum += to_proxy(decode(load_src(at).rgb));
    }
    g_dst[tid] = float4(linear_to_srgb(sum * 0.25), 1.0);
}

void resolve_pass(uint2 tid) {
    if (tid.x >= g_src_w || tid.y >= g_src_h) {
        return;
    }
    float4 source = g_src.Load(int3(tid, 0));
    float3 original = decode(source.rgb);
    float3 shown;
    float3 given;
    if (g_same_size != 0) {
        shown = g_proxy.Load(int3(tid, 0)).rgb;
        given = g_model.Load(int3(tid, 0)).rgb;
    } else {
        float2 uv = (float2(tid) + 0.5) / float2(g_src_w, g_src_h);
        shown = g_proxy.SampleLevel(g_linear, uv, 0).rgb;
        given = g_model.SampleLevel(g_linear, uv, 0).rgb;
    }
    float3 before = max(original, 0.0);
    float3 result =
        (before + K) * (srgb_to_linear(given) + K) / (srgb_to_linear(shown) + K) - K;
    if (g_hdr != 0) {
        // Brightening is held to `g_max_ratio` of the pixel's light (plus
        // a floor): a highlight in a part the model brightened as a whole.
        float was = dot(before, LUMA);
        float now = dot(max(result, 0.0), LUMA);
        float most = was * g_max_ratio + 0.02;
        if (now > most) {
            result *= most / now;
        }
    }
    // Colour outside BT.709, which the proxy cannot hold, is kept as it was.
    result += min(original, 0.0);
    g_dst[tid] = float4(encode(finite_or_zero(result)), source.a);
}

float3 load_work(int2 at) {
    int2 q = clamp(at, int2(0, 0), int2((int)g_work_w - 1, (int)g_work_h - 1));
    return srgb_to_linear(g_src.Load(int3(q, 0)).rgb);
}

// Smooth YCbCr skin-tone detector so faces keep natural skin smoothness while
// materials (asphalt, metal, foliage, cloth) receive crisp micro-structure.
float skin_mask(float3 srgb) {
    float cb = -0.168736 * srgb.r - 0.331264 * srgb.g + 0.500000 * srgb.b + 0.5;
    float cr =  0.500000 * srgb.r - 0.418688 * srgb.g - 0.081312 * srgb.b + 0.5;
    float m_cb = smoothstep(0.28, 0.34, cb) * (1.0 - smoothstep(0.47, 0.53, cb));
    float m_cr = smoothstep(0.51, 0.56, cr) * (1.0 - smoothstep(0.66, 0.72, cr));
    return saturate(m_cb * m_cr);
}

// Cross-vendor D3D12 Compute Neural-Style Rendering pass (AMD RDNA2/3/4, Intel Arc, NVIDIA):
// Edge-preserving bilateral multi-scale micro-structure, local shadow/highlight tone mapping,
// skin-aware preservation, and 4 style profiles — runs at working size before resolve_pass.
void compute_nr_pass(uint2 tid) {
    if (tid.x >= g_work_w || tid.y >= g_work_h) {
        return;
    }
    int2 p = int2(tid);
    float3 c_srgb = g_src.Load(int3(p, 0)).rgb;
    float3 c = srgb_to_linear(c_srgb);
    float luma_c = dot(c, LUMA);

    // Fine 4-neighbour + wide 4-neighbour edge-preserving bilateral filter (prevents halos)
    static const int2 FINE_OFF[4] = { int2(1, 0), int2(-1, 0), int2(0, 1), int2(0, -1) };
    static const int2 WIDE_OFF[4] = { int2(2, 2), int2(-2, 2), int2(2, -2), int2(-2, -2) };

    float3 fine_acc = c;
    float fine_w = 1.0;
    [unroll] for (int i = 0; i < 4; ++i) {
        float3 n = load_work(p + FINE_OFF[i]);
        float dl = dot(n, LUMA) - luma_c;
        float w = exp(-dl * dl * 28.0);
        fine_acc += n * w;
        fine_w += w;
    }
    float3 fine_blur = fine_acc / fine_w;

    float3 wide_acc = fine_blur;
    float wide_w = 1.0;
    [unroll] for (int j = 0; j < 4; ++j) {
        float3 n = load_work(p + WIDE_OFF[j]);
        float dl = dot(n, LUMA) - luma_c;
        float w = exp(-dl * dl * 12.0);
        wide_acc += n * w;
        wide_w += w;
    }
    float3 wide_blur = wide_acc / wide_w;

    float skin = skin_mask(c_srgb) * saturate(g_skin_protect);
    float struct_strength = clamp(g_local_structure, 0.0, 1.5) * (1.0 - 0.72 * skin);

    // Edge-clamped micro-structure detail enhancement
    float3 detail = c - fine_blur;
    float3 clamped_detail = clamp(detail, -0.14, 0.14);
    float3 out_lin = max(c + clamped_detail * (0.68 * struct_strength), 0.0);

    // Local bilateral tone balance (lifts dark midtones, enriches material depth)
    float luma_wide = dot(wide_blur, LUMA);
    float tone_strength = clamp(g_local_tone, -0.5, 1.0);
    float local_diff = luma_c - luma_wide;
    float shadow_lift = (1.0 - smoothstep(0.02, 0.36, luma_wide)) * max(tone_strength, 0.0) * 0.16;
    float tone_gain = clamp(1.0 + local_diff * (0.45 * tone_strength) + shadow_lift, 0.72, 1.42);
    out_lin *= tone_gain;

    // 4 Style Profiles (0 Natural, 1 Photoreal, 2 Cinematic, 3 Vivid)
    float l_out = dot(out_lin, LUMA);
    if (g_style == 1) {
        // Photoreal: clean filmic S-curve micro-contrast + balanced daylight neutrality
        float3 s_curve = out_lin * out_lin * (3.0 - 2.0 * saturate(out_lin));
        out_lin = lerp(out_lin, s_curve, 0.16);
        out_lin = lerp(float3(l_out, l_out, l_out), out_lin, 1.05);
    } else if (g_style == 2) {
        // Cinematic: warm golden Vice highlights + cool deep twilight shadows
        float hi = smoothstep(0.30, 0.85, l_out);
        float sh = 1.0 - smoothstep(0.0, 0.35, l_out);
        float3 tint = lerp(float3(1.0, 1.0, 1.0), float3(1.06, 1.01, 0.94), hi)
                    * lerp(float3(1.0, 1.0, 1.0), float3(0.94, 0.98, 1.07), sh);
        out_lin *= tint;
        out_lin = lerp(float3(l_out, l_out, l_out), out_lin, 1.08);
    } else if (g_style == 3) {
        // Vivid: rich neon Vice saturation + crisp luminance punch
        out_lin = lerp(float3(l_out, l_out, l_out), out_lin, 1.22);
        out_lin = pow(max(out_lin, 1e-6), 1.04);
    } else {
        // Natural: gentle fidelity boost
        out_lin = lerp(float3(l_out, l_out, l_out), out_lin, 1.02);
    }

    // Soft highlight roll-off + intensity blend against original proxy
    float strength = clamp(g_intensity, 0.0, 1.5);
    float3 blended = lerp(c, out_lin, min(strength, 1.0));
    if (strength > 1.0) {
        blended = max(blended + (out_lin - c) * (strength - 1.0) * 0.55, 0.0);
    }
    g_dst[tid] = float4(linear_to_srgb(saturate(blended)), 1.0);
}

[numthreads(8, 8, 1)]
void main(uint3 tid : SV_DispatchThreadID) {
    if (g_mode == 0) {
        encode_pass(tid.xy);
    } else if (g_mode == 2) {
        compute_nr_pass(tid.xy);
    } else {
        resolve_pass(tid.xy);
    }
}
