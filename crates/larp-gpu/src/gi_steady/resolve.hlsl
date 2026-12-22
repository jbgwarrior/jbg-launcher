// 34fb51b8a0312e82, compute: temporal resolve of the diffuse, specular and translucent GI, with
// steady history near vehicles (no dark ghost trail behind cars).
//
// Taken from Pina Colada's shaders/replace/34fb51b8a0312e82.compute{,.steady}.hlsl
// (GPL-3.0-or-later; the steady history is Beer 0.13.1's), its interface rewritten to the one
// LMB's translation of this program has, which `gi_steady.rs` checks before it uses this code:
// - b0: user data; dwords 6 and 7 hold the promoted constant buffers' 12-bit row offsets
// - b0..b3, space2: constant buffers promoted to root CBVs
// - b0, b1, space3: descriptor tables 0 and 1, bits 28..29 of an entry a raw view's dword shift
// - t0.., u0.., space4: the tables' views
// - s2, s3: the title's global static samplers
//
// Built with DXC 1.8 (`gi_steady.rs` embeds the result):
//   dxc -T cs_6_6 -E main -HV 2021 -O3 -Fo resolve.dxil resolve.hlsl

#define STEADY_FRAMES 8

cbuffer UserData : register(b0) { uint4 ud[2]; };
cbuffer CbMain    : register(b0, space2) { uint4 cbMain_v[4096]; };
cbuffer CbTonemap : register(b1, space2) { uint4 cbTonemap_v[4096]; };
cbuffer CbPrevVP  : register(b2, space2) { uint4 cbPrevVP_v[4096]; };
cbuffer CbTile    : register(b3, space2) { uint4 cbTile_v[4096]; };
cbuffer Table0    : register(b0, space3) { uint4 table0_v[4096]; };
cbuffer Table1    : register(b1, space3) { uint4 table1_v[4096]; };

uint4 main_row(uint row)    { return cbMain_v[row + (ud[1].z & 4095u)]; }
uint4 tonemap_row(uint row) { return cbTonemap_v[row + ((ud[1].z >> 12u) & 4095u)]; }
uint4 prev_vp_row(uint row) { return cbPrevVP_v[row + (ud[1].w & 4095u)]; }
uint4 tile_row(uint row)    { return cbTile_v[row + ((ud[1].w >> 12u) & 4095u)]; }

Texture2D<float4> depthTex : register(t0, space4);
ByteAddressBuffer camBuf : register(t1, space4);
Texture2D<uint4> tileMaskTex : register(t2, space4);
Texture2D<float4> gbufNormTex : register(t3, space4);
Texture2D<uint4> gbufRoughTex : register(t4, space4);
ByteAddressBuffer expBuf : register(t5, space4);
Texture2D<uint4> gbufMatTex : register(t6, space4);
Texture2D<float4> curDiffTex : register(t7, space4);
Texture2D<float4> mvTex : register(t8, space4);
Texture2D<float4> prevDepthTex : register(t9, space4);
Texture2D<float4> prevNormTex : register(t10, space4);
Texture2D<float4> prevMetaTex : register(t11, space4);
ByteAddressBuffer prevExpBuf : register(t12, space4);
Texture2D<float4> prevDiffTex : register(t13, space4);
Texture2D<float4> halfDepthAoTex : register(t14, space4);
Texture2D<uint4> giFlagsTex : register(t15, space4);
Texture2D<float4> curSpecTex : register(t16, space4);
Texture2D<float4> expLutTex : register(t17, space4);
Texture2D<float4> prevSpecTex : register(t18, space4);
Texture2D<float4> curTransTex : register(t19, space4);
Texture2D<float4> prevTransTex : register(t20, space4);
Texture2D<uint4> curHalfTex : register(t21, space4);
Texture2D<uint4> prevHalfTex : register(t22, space4);

// One per tab1 entry the program stores to (uavTab1_<byte offset of the entry>).
RWTexture2D<float4> uavTab1_736 : register(u0, space4);
RWTexture2D<float4> uavTab1_640 : register(u1, space4);
RWTexture2D<float4> uavTab1_704 : register(u2, space4);
RWTexture2D<float4> uavTab1_672 : register(u3, space4);
RWTexture2D<float4> uavTab1_512 : register(u4, space4);
RWTexture2D<float4> uavTab1_576 : register(u5, space4);
RWTexture2D<float4> uavTab1_544 : register(u6, space4);
RWTexture2D<float4> uavTab1_608 : register(u7, space4);
RWTexture2D<float4> uavTab1_800 : register(u8, space4);
RWTexture2D<float4> uavTab1_768 : register(u9, space4);
RWTexture2D<float4> uavTab1_832 : register(u10, space4);

SamplerState s0 : register(s2);
SamplerState s1 : register(s3);

static const float3 LUMA_WEIGHTS = float3(0.212500006f, 0.715399981f, 0.0720999986f);

// Byte shift of raw view 0 camBuf (table 1 entry 0), 1 expBuf (table 0 entry 23) or
// 2 prevExpBuf (table 0 entry 38).
uint srv_bias(uint idx)
{
    uint word = idx == 0u ? table1_v[0].x : (idx == 1u ? table0_v[5].w : table0_v[9].z);
    return (word >> 27u) & 12u;
}

float3 decode_oct(float2 e)
{
    float nz = 1.0f - abs(e.x) - abs(e.y);
    float t  = saturate(-nz);
    float2 xy = e + select(e >= 0.0f, -t, t);
    return normalize(float3(xy, nz));
}

float2 encode_oct_unorm(float3 n)
{
    float invL1 = 1.0f / (abs(n.x) + abs(n.y) + abs(n.z));
    float2 oct = n.xy * invL1;
    float negZ = saturate(-n.z * invL1);
    oct += select(oct >= 0.0f, negZ, -negZ);
    return oct * 0.5f + 0.5f;
}

uint pack_rgb9e5(float3 rgb)
{
    float3 c = min(max(rgb, 0.0f), 65408.0f);
    float maxC = max(1.52587891e-05f, max(c.x, max(c.y, c.z)));
    uint e = (asuint(maxC) + 125845504u) & 2139095040u;
    float bias = asfloat(e);
    uint r = asuint(bias + c.x) & 511u;
    uint g = asuint(bias + c.y);
    uint b = asuint(bias + c.z);
    return ((e << 4u) + 268435456u) | (b << 18u) | (g << 9u) | r;
}

float3 tonemap_fwd(float3 c, float s)
{
    return c / mad(s, dot(c, LUMA_WEIGHTS), 1.0f);
}

float3 tonemap_inv(float3 c, float s)
{
    return c / mad(-dot(c, LUMA_WEIGHTS), s, 1.0f);
}

float3 weighted_gather_rgb(float4 w, float4 gR, float4 gG, float4 gB)
{
    bool4 pos = (w > 0.0f);
    return float3(
        dot(select(pos, gR, 0.0f), w),
        dot(select(pos, gG, 0.0f), w),
        dot(select(pos, gB, 0.0f), w));
}

#if STEADY_FRAMES > 0
#ifndef STEADY_FILL
#define STEADY_FILL 3
#endif
#ifndef STEADY_MOVING
#define STEADY_MOVING 2
#endif
#ifndef STEADY_STILL
#define STEADY_STILL 0.5f
#endif

uint steady_class(uint m)
{
    uint id3 = m & 7u;
    return select((m & 3u) == 1u, 1u, select(id3 == 2u, 2u, select((id3 == 3u) | ((m & 64u) != 0u), 3u, 0u)));
}

float3 steady_fill(Texture2D<float4> diffTex, Texture2D<float4> zTex, Texture2D<uint4> matTex,
                   int2 at, int2 last, float3 centre, float z, float2 zParams, uint cls, float scale)
{
    static const int2 OFFS[8] = {
        int2(-2, -2), int2(0, -2), int2(2, -2), int2(-2, 0),
        int2(2, 0),   int2(-2, 2), int2(0, 2),  int2(2, 2)
    };
    float3 sum = select(centre > 1.0f, sqrt(centre), centre);
    float  n = 1.0f;
    float  invZ = 1.0f / max(9.99999975e-06f, z);
    [unroll]
    for (uint i = 0u; i < 8u; i++)
    {
        int3  p = int3(clamp(at + OFFS[i], int2(0, 0), last), 0);
        float d = zTex.Load(p).x;
        float nz = zParams.x / ((zParams.y + 1.0f) - d);
        bool  ok = (d != 0.0f) & (abs(nz - z) * invZ < 0.0500000007f) &
                   (steady_class(matTex.Load(p).y) == cls);
        float3 c = diffTex.Load(p).xyz * scale;
        sum += select(ok, select(c > 1.0f, sqrt(c), c), 0.0f);
        n += select(ok, 1.0f, 0.0f);
    }
    float3 m = sum / n;
    return select(m > 1.0f, m * m, m);
}

bool steady_search(Texture2D<float4> zTex, Texture2D<float4> nTex, Texture2D<float4> mTex,
                   int2 base, float2 at, int2 last, float z, float3 N, uint cls,
                   float depthScale, float depthBias,
                   out int2 found, out float foundRelDz, out float foundNdot, out uint foundMeta, out float foundSignedDepth)
{
    found = base;
    foundRelDz = 0.0f;
    foundNdot = 0.0f;
    foundMeta = 0u;
    foundSignedDepth = 0.0f;
    float best = 0.0f;
    float invZ = 1.0f / max(9.99999975e-06f, z);
    [loop]
    for (int oy = -2; oy <= 3; oy++)
    {
        [loop]
        for (int ox = -2; ox <= 3; ox++)
        {
            int2 p = base + int2(ox, oy);
            [branch]
            if (all(p >= 0) & all(p < last))
            {
                float  sd = zTex.Load(int3(p, 0)).x;
                float  d = abs(sd);
                uint   m = asuint(mTex.Load(int3(p, 0)).x);
                float  dz = d - z;
                float  rel = min(abs(dz), abs(dz + depthBias)) * invZ;
                float2 off = float2(p) - at;
                float  score = (1.0f - saturate(rel * depthScale)) * (1.0f + (float)(m & 15u)) / (1.0f + dot(off, off));
                [branch]
                if ((d != 0.0f) & ((m >> 6u) == cls) & (score > best))
                {
                    float ndot = dot(decode_oct(mad(nTex.Load(int3(p, 0)).xy, 2.0f, -1.0f)), N);
                    if (ndot >= 0.75f)
                    {
                        best = score;
                        found = p;
                        foundRelDz = rel;
                        foundNdot = ndot;
                        foundMeta = m;
                        foundSignedDepth = sd;
                    }
                }
            }
        }
    }
    return best > 0.0f;
}
#endif

[WaveSize(32)]
[numthreads(32, 1, 1)]
void main(uint3 group : SV_GroupID)
{
    // One console group of 8x4 pixels a wave, as the translation lays its lanes out.
    const uint lane = WaveGetLaneIndex();
    const uint2 pix = uint2(group.x * 8u + (lane & 7u), group.y * 4u + (lane >> 3u));
    const float2 pixF = float2(pix);

    // 1. Load main CBV and screen-bounds early-out.
    float4 screenParams = asfloat(main_row(1u));
    float2 maxCoord = screenParams.xy - 1.0f;
    if ((pixF.x > maxCoord.x) | (pixF.y > maxCoord.y))
    {
        return;
    }

    uint4 cbMain32 = main_row(2u);
    const uint enableReproj = cbMain32.x;
    const uint packFlag     = cbMain32.w;
    const uint packSpecFlag = tonemap_row(42u).x;

    const uint camBias = srv_bias(0u);

    // 2. Depth == 0 or optional 16x16 tile skip mask -> unified early clear.
    float depth = depthTex.Load(int3(pix, 0)).x;
    bool doClear = (depth == 0.0f);
    if (!doClear)
    {
        uint2 tileEnable = tile_row(157u).zw; // +2512 .zw
        if ((tileEnable.x != 0u) & (tileEnable.y != 0u))
        {
            doClear = (tileMaskTex.Load(int3(pix >> 4u, 0)).x != 0u);
        }
    }

    if (doClear)
    {
        // Match the independent diffuse and translucent history targets below.
        if (packFlag != 0u)
            uavTab1_736[pix] = 0.0f;
        else
            uavTab1_704[pix] = 0.0f;

        if (packSpecFlag != 0u)
            uavTab1_640[pix] = 0.0f;
        else
            uavTab1_672[pix] = 0.0f;

        float clearDepth = asfloat(camBuf.Load(camBias + 56u));
        RWTexture2D<float4> outLinearDepth = uavTab1_512;
        RWTexture2D<float4> outNormalOct   = uavTab1_576;
        outLinearDepth[pix] = clearDepth.xxxx;
        outNormalOct[pix]   = 0.0f;
        return;
    }

    // 3. Load only the immediate G-buffer / diffuse SRVs here (defer late history,
    //    specular, translucent, half-res, and UAV descriptor loads to point-of-use
    //    to avoid holding ~20 unused descriptor VGPRs live across bilateral reprojection).
    const float2 uv = saturate((pixF + 0.5f) * screenParams.zw);

    // 4. Load current G-buffer, exposure, camera basis, and motion vector.
    float2 expCur = asfloat(expBuf.Load2(srv_bias(1u)));

    float3 normRGB   = gbufNormTex.Load(int3(pix, 0)).xyz;
    uint   roughWord = gbufRoughTex.Load(int3(pix, 0)).x;
    uint   matFlags  = gbufMatTex.Load(int3(pix, 0)).y;
    float3 curDiff   = curDiffTex.Load(int3(pix, 0)).xyz * expCur.x;
    float2 mv        = mvTex.SampleLevel(s0, uv, 0.0f).xy;

    float4 cam8    = asfloat(camBuf.Load4(camBias + 8u));
    float4 cam24   = asfloat(camBuf.Load4(camBias + 24u));
    float3 cam40   = asfloat(camBuf.Load3(camBias + 40u));
    float2 mvScale = asfloat(camBuf.Load2(camBias + 76u));

    // Decode 24-bit packed 12+12 octahedral normal.
    uint3 n8 = uint3(255.0f * normRGB);
    uint n24 = n8.x | (n8.y << 8u) | (n8.z << 16u);
    float2 octRaw = mad(0.000488400517f, float2(n24 & 4095u, (n24 >> 12u) & 4095u), -1.0f);
    float3 N = decode_oct(octRaw);

    // Decode roughness and material surface class (branchless).
    uint roughBits3 = (roughWord >> 4u) & 7u;
    uint roughBits4 = roughWord & 15u;
    bool roughBit7  = ((roughWord >> 7u) & 1u) != 0u;
    float rough3 = (float)roughBits3 * 0.142857149f;
    float rough4 = (float)roughBits4 * 0.0666666701f;

    uint matId3 = matFlags & 7u;
    uint matId2 = matFlags & 3u;
    bool isMat1 = (matId2 == 1u);
    bool isMat2 = (matId3 == 2u);
    bool isMat1Or2 = isMat1 | isMat2;
    uint surfaceClass = select(isMat1, 1u,
        select(isMat2, 2u,
        select((matId3 == 3u) | ((matFlags & 64u) != 0u), 3u, 0u)));

    // Reconstruct linear depth and view/world-relative position.
    float2 ndc = float2(mad(uv.x, 2.0f, -1.0f), mad(uv.y, -2.0f, 1.0f));
    float linearZ = cam8.x / ((cam8.y + 1.0f) - depth);
    float3 rayDir = float3(
        mad(cam8.z,  ndc.x, mad(cam8.w,  ndc.y, cam24.x)),
        mad(cam24.y, ndc.x, mad(cam24.z, ndc.y, cam24.w)),
        mad(cam40.x, ndc.x, mad(cam40.y, ndc.y, cam40.z)));
    float3 pos = rayDir * linearZ;

    // Reprojected UV and gather coordinates.
    float2 prevUV = mad(mvScale, mv, uv);
    float2 prevPixF = mad(screenParams.xy, prevUV, -0.5f);
    float2 gatherUV = (floor(prevPixF) + 1.0f) * screenParams.zw;

    // 5. Temporal reprojection and diffuse GI accumulation.
#ifndef NEON_SPEC
#define NEON_SPEC 1
#endif
#ifndef NEON_HISTORY
#define NEON_HISTORY 1
#endif
#if NEON_SPEC
    bool4 specValid = false;
#endif
    float4 reprojW = 0.0f;
    float3 diffOut = curDiff;
    float  blendFactor = 0.0f;
    float  specHistFactor = 1.0f;
    int    effHistCount = 1;
    float  negMaxPrevDepth = asfloat(0x80000000u);
    float  prevExp = 0.0f;
#if STEADY_FRAMES > 0
    bool   steadyBlended = false;
#endif

    bool reprojInBounds = (enableReproj != 0u) &
        (abs(mad(prevUV.x, 2.0f, -1.0f)) < 1.0f) &
        (abs(mad(prevUV.y, -2.0f, 1.0f)) < 1.0f);

    if (reprojInBounds)
    {
        float4 signedDepth = prevDepthTex.GatherRed(s0, gatherUV);
#if NEON_SPEC
        // Signed linear depth encodes whether the previous pixel wrote specular GI.
        specValid = signedDepth < 0.0f;
#endif
        float4 gPrevDepth = abs(signedDepth);
        float4 gPrevNormX = prevNormTex.GatherRed(s0, gatherUV);
        float4 gPrevNormY = prevNormTex.GatherGreen(s0, gatherUV);
        uint4  gPrevMeta  = asuint(prevMetaTex.GatherRed(s0, gatherUV));

        // Reproject current position through previous view-projection to gauge parallax speed.
        float4 r0 = asfloat(prev_vp_row(26u));
        float4 r1 = asfloat(prev_vp_row(27u));
        float4 r2 = asfloat(prev_vp_row(28u));
        float4 r3 = asfloat(prev_vp_row(29u));

        float3 clipXYW = pos.x * r0.xyw + pos.y * r1.xyw + pos.z * r2.xyw + r3.xyw;
        float2 clipNdc = clipXYW.xy / clipXYW.z;
        float du = mad(-0.5f, clipNdc.x, prevUV.x - 0.5f);
        float dv = prevUV.y - mad(clipNdc.y, -0.5f, 0.5f);
        float uvDiff = sqrt(du * du + dv * dv);
        float motionFactor = saturate(999.999939f * uvDiff);
        float normalMotionTerm = saturate(250.0f * uvDiff);

        float maxPrevDepth = max(max(gPrevDepth.w, gPrevDepth.z), max(gPrevDepth.x, gPrevDepth.y));
        negMaxPrevDepth = -maxPrevDepth;

        float2 cbMain256 = asfloat(main_row(16u).zw); // +256 .zw
        float  depthRejSlow = asfloat(main_row(7u).w); // +112 .w
        float  depthRejScale = select(motionFactor > 0.5f, cbMain256.x, depthRejSlow);
        float  depthBias = cbMain256.y;

        uint3 cbMain128 = main_row(8u).yzw; // +128 .yzw
        int   maxHistA = asint(cbMain128.x);
        int   maxHistB = asint(cbMain128.y);
        float normalRejParam = asfloat(cbMain128.z);

        // Vectorized 4-tap bilateral reprojection weights (Gather order: .w=(0,0), .z=(1,0), .x=(0,1), .y=(1,1)).
#if NEON_HISTORY
        int2 basePos = int2(floor(prevPixF));
#else
        int2 basePos = int2(prevPixF);
#endif
        int2 maxCoordI = int2(maxCoord);
        bool x0Ok = (basePos.x >= 0) & (basePos.x < maxCoordI.x);
        bool x1Ok = ((basePos.x + 1) >= 0) & ((basePos.x + 1) < maxCoordI.x);
        bool y0Ok = (basePos.y >= 0) & (basePos.y < maxCoordI.y);
        bool y1Ok = ((basePos.y + 1) >= 0) & ((basePos.y + 1) < maxCoordI.y);
        bool4 tapValid = and(bool4(x0Ok & y1Ok, x1Ok & y1Ok, x1Ok & y0Ok, x0Ok & y0Ok), (gPrevDepth != 0.0f));

        float invSafeZ = 1.0f / max(9.99999975e-06f, linearZ);
        float4 dz = gPrevDepth - linearZ;
        float4 relDz = min(abs(dz), abs(dz + depthBias)) * invSafeZ;
        uint4  tapClass = gPrevMeta >> 6u;
        float4 tapRough2 = (float4)((gPrevMeta >> 4u) & 3u) * 0.333333343f;
        float4 tapHist = (float4)(gPrevMeta & 15u);

#if NEON_HISTORY
        // Reject zero-history taps and disocclusions before renormalization.
        tapValid = and(tapValid, and(tapHist > 0.0f, relDz < 0.05f));
#endif
        float4 disocc = select(tapClass == surfaceClass, saturate(relDz * depthRejScale), 1.0f);
        float accNormalConf = 0.0f;

        if (normalRejParam > 0.0f)
        {
            float4 ex = mad(gPrevNormX, 2.0f, -1.0f);
            float4 ey = mad(gPrevNormY, 2.0f, -1.0f);
            float4 nz = 1.0f - abs(ex) - abs(ey);
            float4 t  = saturate(-nz);
            float4 ox = ex + select(ex >= 0.0f, -t, t);
            float4 oy = ey + select(ey >= 0.0f, -t, t);
            float4 invL = rsqrt(ox * ox + oy * oy + nz * nz);
            float4 ndot = (ox * N.x + oy * N.y + nz * N.z) * invL;
            disocc = select(ndot < 0.75f, 1.0f, disocc);

            float normalMotionScale = normalRejParam * normalMotionTerm;
            float4 nConf = select(tapValid, saturate(100.0f * ((0.00999999978f - normalMotionScale) + ndot)), 0.0f);
            float maxNConf = max(max(nConf.x, nConf.y), max(nConf.z, nConf.w));
            accNormalConf = select((surfaceClass - 1u) < 2u, maxNConf, select(any(tapValid), 1.0f, 0.0f));
        }

        float2 f = frac(prevPixF);
        float2 omf = 1.0f - f;
        float4 bilinW = float4(omf.x * f.y, f.x * f.y, f.x * omf.y, omf.x * omf.y);
        reprojW = select(tapValid, bilinW * (1.0f - disocc), 0.0f);

        float wSum = reprojW.x + reprojW.y + reprojW.z + reprojW.w;
#if STEADY_FRAMES > 0
        bool searched = false;
        [branch]
        if ((wSum <= 0.0f) & (normalRejParam > 0.0f) & (motionFactor < STEADY_STILL))
        {
            int2  foundAt;
            float foundRelDz;
            float foundNdot;
            uint  foundMeta;
            float foundSignedDepth;
            searched = steady_search(prevDepthTex, prevNormTex, prevMetaTex, basePos, prevPixF, maxCoordI, linearZ, N, surfaceClass,
                                     depthRejScale, depthBias, foundAt, foundRelDz, foundNdot, foundMeta, foundSignedDepth);
            if (searched)
            {
                gatherUV = (float2(foundAt) + 1.0f) * screenParams.zw;
                reprojW = float4(0.0f, 0.0f, 0.0f, 1.0f);
#if NEON_SPEC
                specValid = bool4(false, false, false, foundSignedDepth < 0.0f);
#endif
                wSum = 1.0f;
                relDz = foundRelDz;
                tapHist = (float)(foundMeta & 15u);
                tapRough2 = (float)((foundMeta >> 4u) & 3u) * 0.333333343f;
                float foundNConf = saturate(100.0f * ((0.00999999978f - normalRejParam * normalMotionTerm) + foundNdot));
                accNormalConf = select((surfaceClass - 1u) < 2u, foundNConf, 1.0f);
                negMaxPrevDepth = min(negMaxPrevDepth, -1.0f);
            }
        }
#endif
        if (wSum > 0.0f)
        {
            float invWSum = 1.0f / wSum;
            reprojW *= invWSum;

            float histSum = dot(reprojW, tapHist);
            int histCount = (int)mad(histSum, 1.0f, 0.5f) + 1;

            float4 depthPenalty = mad(-0.5f * saturate(64.0f * relDz), motionFactor, 1.0f);
            float reprojConf = dot(reprojW, depthPenalty) * accNormalConf;

            // Load previous exposure, previous diffuse history, and half-res bilateral AO.
            prevExp = asfloat(prevExpBuf.Load(srv_bias(2u)));

            float4 gDiffR = prevDiffTex.GatherRed(s1, gatherUV);
            float4 gDiffG = prevDiffTex.GatherGreen(s1, gatherUV);
            float4 gDiffB = prevDiffTex.GatherBlue(s1, gatherUV);
            float3 prevDiff = weighted_gather_rgb(reprojW, gDiffR, gDiffG, gDiffB) * prevExp;

            float3 cbMain512 = asfloat(main_row(32u).xyz);
            float  useRoughDisocc = asfloat(main_row(13u).w); // +208 .w
            float  specHistScale  = asfloat(main_row(30u).z); // +480 .z

            float conf = reprojConf;
            if (((matFlags & 23u) != 3u) & (useRoughDisocc > 0.0f) & !roughBit7 & (matId3 != 5u))
            {
                float4 gHalfZ = halfDepthAoTex.GatherGreen(s1, uv);
                float2 halfF = frac(mad(cbMain512.xy, uv, -0.5f));
                float2 halfOmf = 1.0f - halfF;
                float invSafeZ2 = 1.0f / max(0.00100000005f, linearZ);

                float4 halfPass = select(abs(gHalfZ - linearZ) * invSafeZ2 < 0.0500000007f, 1.0f, 0.0f);
                float4 hw = halfPass * float4(
                    halfF.y * halfOmf.x,
                    halfF.x * halfF.y,
                    halfF.x * halfOmf.y,
                    halfOmf.x * halfOmf.y);

                float halfAo = 1.0f;
                if (any(hw > 0.0f))
                {
                    float4 gHalfAo = halfDepthAoTex.GatherRed(s1, uv);
                    halfAo = dot(gHalfAo, hw) / (hw.x + hw.y + hw.z + hw.w);
                }

                float ao1 = saturate(halfAo);
                float ao2 = ao1 * ao1;
                float ao4 = ao2 * ao2;
                float prevRough2 = dot(reprojW, tapRough2);
                float2 cbMain176 = asfloat(main_row(11u).zw); // +176 .zw
                float invDenom = 1.0f / (cbMain176.x - cbMain176.y);
                invDenom = select(isinf(invDenom), abs(invDenom), invDenom);
                float roughRamp = saturate((abs(rough3 - prevRough2) - cbMain176.y) * invDenom);
                float roughMod = mad(cbMain512.z, rough3 - 1.0f, 1.0f);
                conf = (reprojConf * ao4) * roughRamp * roughMod;
            }

            float2 cbMain400 = asfloat(main_row(25u).xy);
            float roughMod4 = select(isMat1Or2 & (cbMain400.x > 0.0f), mad(cbMain400.y, 1.0f - rough4, rough4), rough4);

            specHistFactor = specHistScale * roughMod4;
            effHistCount = min((int)max(1.0f, 16.0f * conf * specHistFactor), histCount);
#if STEADY_FRAMES > 0
            float steadyFrames = lerp((float)STEADY_FRAMES, (float)STEADY_MOVING, saturate(motionFactor));
            int steady = (int)(steadyFrames * saturate(reprojConf));
            effHistCount = max(effHistCount, min(histCount, steady));
            effHistCount = select(searched, min(effHistCount, STEADY_FRAMES), effHistCount);
            steadyBlended = true;
            float3 curUse = curDiff;
            [branch]
            if (effHistCount <= STEADY_FILL)
            {
                curUse = steady_fill(curDiffTex, depthTex, gbufMatTex, int2(pix), int2(maxCoord), curDiff, linearZ, cam8.xy, surfaceClass, expCur.x);
            }
#endif
            int clampedHist = min(select(isMat1Or2, maxHistB, maxHistA), effHistCount);
            blendFactor = 1.0f - (1.0f / (float)clampedHist);

            // Perceptually compressed HDR temporal blend for diffuse GI.
            float3 prevComp = select(prevDiff > 1.0f, sqrt(prevDiff), prevDiff);
#if STEADY_FRAMES > 0
            float3 curComp  = select(curUse   > 1.0f, sqrt(curUse),   curUse);
#else
            float3 curComp  = select(curDiff  > 1.0f, sqrt(curDiff),  curDiff);
#endif
            float3 blended  = lerp(curComp, prevComp, blendFactor);
            diffOut = select(blended > 1.0f, blended * blended, blended);
        }
    }

#if STEADY_FRAMES > 0
    [branch]
    if (!steadyBlended)
    {
        diffOut = steady_fill(curDiffTex, depthTex, gbufMatTex, int2(pix), int2(maxCoord), curDiff, linearZ, cam8.xy, surfaceClass, expCur.x);
    }
#endif

    // 6. Store diffuse GI, signed linear depth, octahedral normal, and packed history metadata.
    float3 diffFinal = diffOut * expCur.y;
    uint giFlags = giFlagsTex.Load(int3(pix, 0)).y;
    bool hasSpec  = ((giFlags >> 2u) & 1u) != 0u;
    bool hasTrans = (giFlags & 8u) != 0u;

    if (packFlag != 0u)
    {
        RWTexture2D<float4> outDiffP = uavTab1_736;
        outDiffP[pix] = asfloat(pack_rgb9e5(diffFinal)).xxxx;
    }
    else
    {
        RWTexture2D<float4> outDiffU = uavTab1_704;
        outDiffU[pix] = float4(diffFinal, 0.0f);
    }

    RWTexture2D<float4> outLinearDepth = uavTab1_512;
    RWTexture2D<float4> outMeta        = uavTab1_544;
    RWTexture2D<float4> outNormalOct   = uavTab1_576;

    outLinearDepth[pix] = select(hasSpec, -linearZ, linearZ).xxxx;
    outNormalOct[pix]   = float4(encode_oct_unorm(N), 0.0f, 0.0f);

    uint rough2Packed = (uint)(0.428571463f * (float)roughBits3);
    uint metaWord = (surfaceClass << 6u) | (rough2Packed << 4u) | (uint)min(15, effHistCount);
    outMeta[pix] = asfloat(metaWord).xxxx;

    // Lazily compute shared tonemap parameters and view-ray alignment only when needed.

    float tonemapScale = 0.0f;
    float viewAlign = 0.0f;
    if (hasSpec | (hasTrans & (blendFactor > 0.0f)))
    {
        tonemapScale = asfloat(tonemap_row(9u).x) * expLutTex.Load(int3(0, 0, 0)).x;

        if (blendFactor > 0.0f)
        {
            float3 pr0 = asfloat(main_row(21u).xyz);
            float3 pr1 = asfloat(main_row(22u).xyz);
            float3 pr2 = asfloat(main_row(23u).xyz);
            float2 prevNdc = float2(mad(prevUV.x, 2.0f, -1.0f), mad(prevUV.y, -2.0f, 1.0f));
            float3 prevRay = float3(
                mad(pr0.x, prevNdc.x, mad(pr0.y, prevNdc.y, pr0.z)),
                mad(pr1.x, prevNdc.x, mad(pr1.y, prevNdc.y, pr1.z)),
                mad(pr2.x, prevNdc.x, mad(pr2.y, prevNdc.y, pr2.z)));
            float3 prevDir = normalize(prevRay * negMaxPrevDepth);
            float3 curDir  = normalize(pos);
            viewAlign = saturate((-dot(curDir, prevDir) - 0.995000005f) * 200.000198f);
        }
    }

    // 7. Specular GI temporal accumulation.
    if (hasSpec)
    {
        float3 curSpec = curSpecTex.Load(int3(pix, 0)).xyz * expCur.x;
        float3 tmSpec  = tonemap_fwd(curSpec, tonemapScale);

        if (blendFactor > 0.0f)
        {
            float4 gSpecR = prevSpecTex.GatherRed(s1, gatherUV);
            float4 gSpecG = prevSpecTex.GatherGreen(s1, gatherUV);
            float4 gSpecB = prevSpecTex.GatherBlue(s1, gatherUV);
#if NEON_SPEC
            float4 sw = select(specValid, reprojW, 0.0f);
            float support = dot(sw, float4(1, 1, 1, 1));
            if (support > 0.00001f) {
                float3 prevSpec = weighted_gather_rgb(
                    sw / support,
                    select(specValid, gSpecR, 0.0f),
                    select(specValid, gSpecG, 0.0f),
                    select(specValid, gSpecB, 0.0f)) * prevExp;
                tmSpec = lerp(
                    tmSpec,
                    tonemap_fwd(prevSpec, tonemapScale),
                    (blendFactor * specHistFactor) * viewAlign * saturate(support));
            }
#else
            float3 prevSpec = weighted_gather_rgb(reprojW, gSpecR, gSpecG, gSpecB) * prevExp;
            float3 tmPrevSpec = tonemap_fwd(prevSpec, tonemapScale);
            tmSpec = lerp(tmSpec, tmPrevSpec, (blendFactor * specHistFactor) * viewAlign);
#endif
        }

        float3 specFinal = tonemap_inv(tmSpec, tonemapScale) * expCur.y;

        if (packSpecFlag != 0u)
        {
            RWTexture2D<float4> outSpec2P = uavTab1_608;
            outSpec2P[pix] = asfloat(pack_rgb9e5(specFinal)).xxxx;
        }
        else
        {
            RWTexture2D<float4> outSpec2U = uavTab1_800;
            outSpec2U[pix] = float4(specFinal, 0.0f);
        }

        RWTexture2D<float4> outSpecAlways = uavTab1_768;
        outSpecAlways[pix] = float4(specFinal, 0.0f);
    }

    // 8. Secondary specular / translucent GI temporal accumulation.
    float3 transFinal = 0.0f;
    if (hasTrans)
    {
        float3 transVal = curTransTex.Load(int3(pix, 0)).xyz * expCur.x;

        if (blendFactor > 0.0f)
        {
            float4 gTR = prevTransTex.GatherRed(s1, gatherUV);
            float4 gTG = prevTransTex.GatherGreen(s1, gatherUV);
            float4 gTB = prevTransTex.GatherBlue(s1, gatherUV);
            float4 tw = select((gTR + gTG + gTB) > 0.0f, reprojW, 0.0f);
            float twSum = tw.x + tw.y + tw.z + tw.w;
            if (twSum > 0.0f)
            {
                float3 prevTransRaw = weighted_gather_rgb(tw, gTR, gTG, gTB) / twSum;
                if (any(prevTransRaw > 0.0f))
                {
                    float3 tmTrans     = tonemap_fwd(transVal, tonemapScale);
                    float3 tmPrevTrans = tonemap_fwd(prevTransRaw * prevExp, tonemapScale);
                    tmTrans = lerp(tmTrans, tmPrevTrans, (blendFactor * specHistFactor) * viewAlign);
                    transVal = tonemap_inv(tmTrans, tonemapScale);
                }
            }
        }

        transFinal = transVal * expCur.y;
    }

    if (packSpecFlag != 0u)
    {
        RWTexture2D<float4> outSpecP = uavTab1_640;
        outSpecP[pix] = select(hasTrans, asfloat(pack_rgb9e5(transFinal)).xxxx, 0.0f);
    }
    else
    {
        RWTexture2D<float4> outSpecU = uavTab1_672;
        outSpecU[pix] = float4(transFinal, 0.0f);
    }

    // 9. Half-resolution 6-5-5 temporal accumulation (even pixels only).
    if (((pix.x | pix.y) & 1u) == 0u)
    {
        uint2 halfPix = pix >> 1u;
        uint cur16 = curHalfTex.Load(int3(halfPix, 0)).x;
        float3 c = float3(
            saturate((float)(cur16 & 63u) * 0.0158730168f),
            saturate((float)((cur16 >> 6u) & 31u) * 0.0322580636f),
            saturate((float)((cur16 >> 11u) & 31u) * 0.0322580636f));

        if ((saturate(prevUV.x) == prevUV.x) & (saturate(prevUV.y) == prevUV.y))
        {
            uint2 prevHalfPix = uint2(round(prevPixF * 0.5f));
            uint prev16 = prevHalfTex.Load(int3(prevHalfPix, 0)).x;
            float3 p = float3(
                saturate((float)(prev16 & 63u) * 0.0158730168f),
                saturate((float)((prev16 >> 6u) & 31u) * 0.0322580636f),
                saturate((float)((prev16 >> 11u) & 31u) * 0.0322580636f));
            c = lerp(c, p, blendFactor);
        }

        uint p0 = (uint)(63.0f * saturate(c.x));
        uint p1 = (uint)(31.0f * saturate(c.y));
        uint p2 = (uint)(31.0f * saturate(c.z));
        uint packed16 = p0 | (p1 << 6u) | (p2 << 11u);

        RWTexture2D<float4> outHalfTex = uavTab1_832;
        outHalfTex[halfPix] = asfloat(packed16).xxxx;
    }
}
