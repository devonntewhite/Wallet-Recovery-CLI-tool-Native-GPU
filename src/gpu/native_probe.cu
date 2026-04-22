#include <cuda_runtime_api.h>
#include <stdint.h>

struct fe256 {
    uint64_t limb[4];
};

struct jacobian_point {
    fe256 x;
    fe256 y;
    fe256 z;
};

__device__ __constant__ uint64_t FIELD_P[4] = {
    0xFFFFFFFEFFFFFC2FULL,
    0xFFFFFFFFFFFFFFFFULL,
    0xFFFFFFFFFFFFFFFFULL,
    0xFFFFFFFFFFFFFFFFULL
};

__device__ __constant__ uint64_t P_MINUS_2[4] = {
    0xFFFFFFFEFFFFFC2DULL,
    0xFFFFFFFFFFFFFFFFULL,
    0xFFFFFFFFFFFFFFFFULL,
    0xFFFFFFFFFFFFFFFFULL
};

__device__ __constant__ uint64_t SECP256K1_GX[4] = {
    0x59F2815B16F81798ULL,
    0x029BFCDB2DCE28D9ULL,
    0x55A06295CE870B07ULL,
    0x79BE667EF9DCBBACULL
};

__device__ __constant__ uint64_t SECP256K1_GY[4] = {
    0x9C47D08FFB10D4B8ULL,
    0xFD17B448A6855419ULL,
    0x5DA4FBFC0E1108A8ULL,
    0x483ADA7726A3C465ULL
};

__device__ inline fe256 fe_zero() {
    fe256 out = {};
    return out;
}

__device__ inline fe256 fe_one() {
    fe256 out = {};
    out.limb[0] = 1;
    return out;
}

__device__ inline fe256 fe_from_const(const uint64_t src[4]) {
    fe256 out;
    out.limb[0] = src[0];
    out.limb[1] = src[1];
    out.limb[2] = src[2];
    out.limb[3] = src[3];
    return out;
}

__device__ inline bool fe_is_zero(const fe256& a) {
    return (a.limb[0] | a.limb[1] | a.limb[2] | a.limb[3]) == 0;
}

__device__ inline bool fe_equals(const fe256& a, const fe256& b) {
    return a.limb[0] == b.limb[0] &&
           a.limb[1] == b.limb[1] &&
           a.limb[2] == b.limb[2] &&
           a.limb[3] == b.limb[3];
}

__device__ inline bool fe_gte_p(const fe256& a) {
    for (int i = 3; i >= 0; --i) {
        if (a.limb[i] > FIELD_P[i]) {
            return true;
        }
        if (a.limb[i] < FIELD_P[i]) {
            return false;
        }
    }
    return true;
}

__device__ inline fe256 fe_sub_p(const fe256& a) {
    fe256 out;
    uint64_t borrow = 0;
    for (int i = 0; i < 4; ++i) {
        uint64_t sub = FIELD_P[i] + borrow;
        borrow = (a.limb[i] < sub) ? 1ULL : 0ULL;
        out.limb[i] = a.limb[i] - sub;
    }
    return out;
}

__device__ inline fe256 fe_add(const fe256& a, const fe256& b) {
    fe256 out;
    uint64_t carry = 0;
    for (int i = 0; i < 4; ++i) {
        uint64_t s = a.limb[i] + b.limb[i];
        uint64_t c1 = (s < a.limb[i]) ? 1ULL : 0ULL;
        uint64_t s2 = s + carry;
        uint64_t c2 = (s2 < s) ? 1ULL : 0ULL;
        out.limb[i] = s2;
        carry = c1 | c2;
    }
    if (carry || fe_gte_p(out)) {
        out = fe_sub_p(out);
    }
    return out;
}

__device__ inline fe256 fe_sub(const fe256& a, const fe256& b) {
    fe256 out;
    uint64_t borrow = 0;
    for (int i = 0; i < 4; ++i) {
        uint64_t sub = b.limb[i] + borrow;
        uint64_t next_borrow = (a.limb[i] < sub) ? 1ULL : 0ULL;
        out.limb[i] = a.limb[i] - sub;
        borrow = next_borrow;
    }
    if (borrow) {
        uint64_t carry = 0;
        for (int i = 0; i < 4; ++i) {
            uint64_t s = out.limb[i] + FIELD_P[i];
            uint64_t c1 = (s < out.limb[i]) ? 1ULL : 0ULL;
            uint64_t s2 = s + carry;
            uint64_t c2 = (s2 < s) ? 1ULL : 0ULL;
            out.limb[i] = s2;
            carry = c1 | c2;
        }
    }
    return out;
}

__device__ inline void add_mul_const(uint64_t out[5], int start_idx, uint64_t value, uint64_t c) {
    uint64_t lo = value * c;
    uint64_t hi = __umul64hi(value, c);
    uint64_t carry = 0;

    if (start_idx < 5) {
        uint64_t s = out[start_idx] + lo;
        uint64_t c1 = (s < out[start_idx]) ? 1ULL : 0ULL;
        out[start_idx] = s;
        carry = hi + c1;
    } else {
        return;
    }

    for (int i = start_idx + 1; i < 5 && carry != 0; ++i) {
        uint64_t s = out[i] + carry;
        carry = (s < out[i]) ? 1ULL : 0ULL;
        out[i] = s;
    }
}

__device__ inline void add_mul_128_at(uint64_t out[8], int idx, uint64_t lo, uint64_t hi) {
    uint64_t carry = 0;
    uint64_t s0 = out[idx] + lo;
    uint64_t c0 = (s0 < out[idx]) ? 1ULL : 0ULL;
    out[idx] = s0;

    uint64_t s1 = out[idx + 1] + hi;
    uint64_t c1 = (s1 < out[idx + 1]) ? 1ULL : 0ULL;
    uint64_t s2 = s1 + c0;
    uint64_t c2 = (s2 < s1) ? 1ULL : 0ULL;
    out[idx + 1] = s2;
    carry = c1 | c2;

    for (int i = idx + 2; i < 8 && carry != 0; ++i) {
        uint64_t s = out[i] + carry;
        carry = (s < out[i]) ? 1ULL : 0ULL;
        out[i] = s;
    }
}

__device__ inline fe256 fe_mul(const fe256& a, const fe256& b) {
    uint64_t prod[8] = {};
    for (int i = 0; i < 4; ++i) {
        for (int j = 0; j < 4; ++j) {
            uint64_t lo = a.limb[i] * b.limb[j];
            uint64_t hi = __umul64hi(a.limb[i], b.limb[j]);
            add_mul_128_at(prod, i + j, lo, hi);
        }
    }

    uint64_t folded[5] = {prod[0], prod[1], prod[2], prod[3], 0};
    const uint64_t c = 0x1000003D1ULL; // 2^32 + 977
    for (int i = 0; i < 4; ++i) {
        add_mul_const(folded, i, prod[4 + i], c);
    }

    while (folded[4] != 0) {
        uint64_t hi = folded[4];
        folded[4] = 0;
        add_mul_const(folded, 0, hi, c);
    }

    fe256 out;
    out.limb[0] = folded[0];
    out.limb[1] = folded[1];
    out.limb[2] = folded[2];
    out.limb[3] = folded[3];
    while (fe_gte_p(out)) {
        out = fe_sub_p(out);
    }
    return out;
}

__device__ inline fe256 fe_square(const fe256& a) {
    return fe_mul(a, a);
}

__device__ inline fe256 fe_mul_u32(const fe256& a, uint32_t k) {
    fe256 out = fe_zero();
    fe256 cur = a;
    uint32_t n = k;
    while (n != 0) {
        if (n & 1U) {
            out = fe_add(out, cur);
        }
        cur = fe_add(cur, cur);
        n >>= 1;
    }
    return out;
}

__device__ inline bool exponent_bit(const uint64_t exp[4], int bit_index) {
    int limb = bit_index / 64;
    int offset = bit_index % 64;
    return ((exp[limb] >> offset) & 1ULL) != 0;
}

__device__ inline fe256 fe_pow_p_minus_2(const fe256& z) {
    fe256 result = fe_one();
    for (int bit = 255; bit >= 0; --bit) {
        result = fe_square(result);
        if (exponent_bit(P_MINUS_2, bit)) {
            result = fe_mul(result, z);
        }
    }
    return result;
}

__device__ inline bool point_is_infinity(const jacobian_point& p) {
    return fe_is_zero(p.z);
}

__device__ inline jacobian_point point_infinity() {
    jacobian_point p;
    p.x = fe_zero();
    p.y = fe_zero();
    p.z = fe_zero();
    return p;
}

__device__ inline jacobian_point point_generator() {
    jacobian_point p;
    p.x = fe_from_const(SECP256K1_GX);
    p.y = fe_from_const(SECP256K1_GY);
    p.z = fe_one();
    return p;
}

__device__ inline jacobian_point point_double(const jacobian_point& p) {
    if (point_is_infinity(p) || fe_is_zero(p.y)) {
        return point_infinity();
    }

    fe256 a = fe_square(p.x);
    fe256 b = fe_square(p.y);
    fe256 c = fe_square(b);
    fe256 x_plus_b = fe_add(p.x, b);
    fe256 d = fe_mul_u32(fe_sub(fe_sub(fe_square(x_plus_b), a), c), 2);
    fe256 e = fe_mul_u32(a, 3);
    fe256 f = fe_square(e);
    fe256 x3 = fe_sub(f, fe_mul_u32(d, 2));
    fe256 y3 = fe_sub(fe_mul(e, fe_sub(d, x3)), fe_mul_u32(c, 8));
    fe256 z3 = fe_mul_u32(fe_mul(p.y, p.z), 2);

    jacobian_point out;
    out.x = x3;
    out.y = y3;
    out.z = z3;
    return out;
}

__device__ inline jacobian_point point_add_mixed(const jacobian_point& p, const fe256& x2, const fe256& y2) {
    if (point_is_infinity(p)) {
        jacobian_point out;
        out.x = x2;
        out.y = y2;
        out.z = fe_one();
        return out;
    }

    fe256 z1z1 = fe_square(p.z);
    fe256 u2 = fe_mul(x2, z1z1);
    fe256 s2 = fe_mul(y2, fe_mul(p.z, z1z1));

    if (fe_equals(u2, p.x)) {
        if (fe_equals(s2, p.y)) {
            return point_double(p);
        }
        return point_infinity();
    }

    fe256 h = fe_sub(u2, p.x);
    fe256 hh = fe_square(h);
    fe256 i = fe_mul_u32(hh, 4);
    fe256 j = fe_mul(h, i);
    fe256 r = fe_mul_u32(fe_sub(s2, p.y), 2);
    fe256 v = fe_mul(p.x, i);
    fe256 x3 = fe_sub(fe_sub(fe_square(r), j), fe_mul_u32(v, 2));
    fe256 y3 = fe_sub(fe_mul(r, fe_sub(v, x3)), fe_mul_u32(fe_mul(p.y, j), 2));
    fe256 z3 = fe_sub(fe_sub(fe_square(fe_add(p.z, h)), z1z1), hh);

    jacobian_point out;
    out.x = x3;
    out.y = y3;
    out.z = z3;
    return out;
}

__device__ inline bool scalar_bit_be(const unsigned char* scalar, int bit_index) {
    int byte_index = bit_index / 8;
    int bit_offset = 7 - (bit_index % 8);
    return ((scalar[byte_index] >> bit_offset) & 1U) != 0;
}

__device__ inline jacobian_point scalar_mul_generator(const unsigned char* scalar) {
    jacobian_point acc = point_infinity();
    fe256 gx = fe_from_const(SECP256K1_GX);
    fe256 gy = fe_from_const(SECP256K1_GY);
    for (int bit = 0; bit < 256; ++bit) {
        acc = point_double(acc);
        if (scalar_bit_be(scalar, bit)) {
            acc = point_add_mixed(acc, gx, gy);
        }
    }
    return acc;
}

__device__ inline void fe_to_be_bytes(const fe256& a, unsigned char* out) {
    for (int limb = 0; limb < 4; ++limb) {
        uint64_t value = a.limb[3 - limb];
        for (int i = 0; i < 8; ++i) {
            out[(limb * 8) + i] = static_cast<unsigned char>((value >> (56 - (8 * i))) & 0xffU);
        }
    }
}

__global__ void secp256k1_pubkeys_kernel(
    const unsigned char* private_scalars,
    unsigned int count,
    unsigned char* out_pubkeys_xy
) {
    unsigned int tid = (blockIdx.x * blockDim.x) + threadIdx.x;
    if (tid >= count) {
        return;
    }

    const unsigned char* scalar = private_scalars + (static_cast<size_t>(tid) * 32);
    jacobian_point point = scalar_mul_generator(scalar);
    if (point_is_infinity(point)) {
        return;
    }

    fe256 z_inv = fe_pow_p_minus_2(point.z);
    fe256 z2 = fe_square(z_inv);
    fe256 z3 = fe_mul(z2, z_inv);
    fe256 x_affine = fe_mul(point.x, z2);
    fe256 y_affine = fe_mul(point.y, z3);

    unsigned char* out = out_pubkeys_xy + (static_cast<size_t>(tid) * 64);
    fe_to_be_bytes(x_affine, out);
    fe_to_be_bytes(y_affine, out + 32);
}

extern "C" int recovery_tool_gpu_cuda_probe(int* device_count, int* runtime_version) {
    if (device_count == nullptr || runtime_version == nullptr) {
        return -1;
    }

    int count = 0;
    cudaError_t count_err = cudaGetDeviceCount(&count);
    if (count_err != cudaSuccess) {
        *device_count = 0;
        *runtime_version = 0;
        return static_cast<int>(count_err);
    }

    int version = 0;
    cudaError_t version_err = cudaRuntimeGetVersion(&version);
    if (version_err != cudaSuccess) {
        *device_count = count;
        *runtime_version = 0;
        return static_cast<int>(version_err);
    }

    *device_count = count;
    *runtime_version = version;
    return 0;
}

__global__ void fill_indices_kernel(unsigned int start_index, unsigned int count, unsigned int* out_indices) {
    unsigned int tid = (blockIdx.x * blockDim.x) + threadIdx.x;
    if (tid < count) {
        out_indices[tid] = start_index + tid;
    }
}

__device__ __forceinline__ uint64_t rotl64(uint64_t x, int shift) {
    return (x << shift) | (x >> (64 - shift));
}

__device__ void keccak_f1600(uint64_t state[25]) {
    __device__ static const uint64_t round_constants[24] = {
        0x0000000000000001ULL, 0x0000000000008082ULL,
        0x800000000000808aULL, 0x8000000080008000ULL,
        0x000000000000808bULL, 0x0000000080000001ULL,
        0x8000000080008081ULL, 0x8000000000008009ULL,
        0x000000000000008aULL, 0x0000000000000088ULL,
        0x0000000080008009ULL, 0x000000008000000aULL,
        0x000000008000808bULL, 0x800000000000008bULL,
        0x8000000000008089ULL, 0x8000000000008003ULL,
        0x8000000000008002ULL, 0x8000000000000080ULL,
        0x000000000000800aULL, 0x800000008000000aULL,
        0x8000000080008081ULL, 0x8000000000008080ULL,
        0x0000000080000001ULL, 0x8000000080008008ULL
    };

    __device__ static const int rho_offsets[25] = {
        0, 1, 62, 28, 27,
        36, 44, 6, 55, 20,
        3, 10, 43, 25, 39,
        41, 45, 15, 21, 8,
        18, 2, 61, 56, 14
    };

    for (int round = 0; round < 24; ++round) {
        uint64_t c[5];
        for (int x = 0; x < 5; ++x) {
            c[x] = state[x] ^ state[x + 5] ^ state[x + 10] ^ state[x + 15] ^ state[x + 20];
        }

        uint64_t d[5];
        for (int x = 0; x < 5; ++x) {
            d[x] = c[(x + 4) % 5] ^ rotl64(c[(x + 1) % 5], 1);
        }

        for (int y = 0; y < 5; ++y) {
            for (int x = 0; x < 5; ++x) {
                state[x + 5 * y] ^= d[x];
            }
        }

        uint64_t b[25];
        for (int y = 0; y < 5; ++y) {
            for (int x = 0; x < 5; ++x) {
                int idx = x + 5 * y;
                int dst_x = y;
                int dst_y = (2 * x + 3 * y) % 5;
                b[dst_x + 5 * dst_y] = rotl64(state[idx], rho_offsets[idx]);
            }
        }

        for (int y = 0; y < 5; ++y) {
            for (int x = 0; x < 5; ++x) {
                state[x + 5 * y] =
                    b[x + 5 * y] ^ ((~b[((x + 1) % 5) + 5 * y]) & b[((x + 2) % 5) + 5 * y]);
            }
        }

        state[0] ^= round_constants[round];
    }
}

__device__ uint64_t load_u64_le(const unsigned char* src) {
    uint64_t out = 0;
    for (int i = 0; i < 8; ++i) {
        out |= static_cast<uint64_t>(src[i]) << (8 * i);
    }
    return out;
}

__device__ void store_u64_le(unsigned char* dst, uint64_t value) {
    for (int i = 0; i < 8; ++i) {
        dst[i] = static_cast<unsigned char>((value >> (8 * i)) & 0xffU);
    }
}

__global__ void keccak_pubkeys_kernel(
    const unsigned char* pubkeys_xy,
    unsigned int count,
    unsigned char* out_hashes
) {
    unsigned int tid = (blockIdx.x * blockDim.x) + threadIdx.x;
    if (tid >= count) {
        return;
    }

    const unsigned char* input = pubkeys_xy + (static_cast<size_t>(tid) * 64);
    uint64_t state[25] = {};
    for (int i = 0; i < 8; ++i) {
        state[i] = load_u64_le(input + (i * 8));
    }
    state[8] ^= 0x01ULL;
    state[16] ^= 0x8000000000000000ULL;

    keccak_f1600(state);

    unsigned char* output = out_hashes + (static_cast<size_t>(tid) * 32);
    for (int i = 0; i < 4; ++i) {
        store_u64_le(output + (i * 8), state[i]);
    }
}

__device__ __constant__ unsigned char SECP256K1_ORDER[32] = {
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFE,
    0xBA, 0xAE, 0xDC, 0xE6, 0xAF, 0x48, 0xA0, 0x3B,
    0xBF, 0xD2, 0x5E, 0x8C, 0xD0, 0x36, 0x41, 0x41
};

__device__ bool secp256k1_scalar_is_valid(const unsigned char* scalar) {
    bool any_non_zero = false;
    for (int i = 0; i < 32; ++i) {
        any_non_zero = any_non_zero || (scalar[i] != 0);
    }
    if (!any_non_zero) {
        return false;
    }

    for (int i = 0; i < 32; ++i) {
        if (scalar[i] < SECP256K1_ORDER[i]) {
            return true;
        }
        if (scalar[i] > SECP256K1_ORDER[i]) {
            return false;
        }
    }
    return false;
}

__global__ void validate_scalars_kernel(
    const unsigned char* private_scalars,
    unsigned int count,
    unsigned char* out_flags
) {
    unsigned int tid = (blockIdx.x * blockDim.x) + threadIdx.x;
    if (tid >= count) {
        return;
    }

    const unsigned char* scalar = private_scalars + (static_cast<size_t>(tid) * 32);
    out_flags[tid] = secp256k1_scalar_is_valid(scalar) ? 1U : 0U;
}

__global__ void expand_scalar_nibbles_kernel(
    const unsigned char* private_scalars,
    unsigned int count,
    unsigned char* out_nibbles
) {
    unsigned int tid = (blockIdx.x * blockDim.x) + threadIdx.x;
    if (tid >= count) {
        return;
    }

    const unsigned char* scalar = private_scalars + (static_cast<size_t>(tid) * 32);
    unsigned char* nibbles = out_nibbles + (static_cast<size_t>(tid) * 64);
    for (int i = 0; i < 32; ++i) {
        unsigned char byte = scalar[i];
        nibbles[2 * i] = static_cast<unsigned char>((byte >> 4) & 0x0fU);
        nibbles[(2 * i) + 1] = static_cast<unsigned char>(byte & 0x0fU);
    }
}

__global__ void expand_scalar_words_kernel(
    const unsigned char* private_scalars,
    unsigned int count,
    uint32_t* out_words
) {
    unsigned int tid = (blockIdx.x * blockDim.x) + threadIdx.x;
    if (tid >= count) {
        return;
    }

    const unsigned char* scalar = private_scalars + (static_cast<size_t>(tid) * 32);
    uint32_t* words = out_words + (static_cast<size_t>(tid) * 8);
    for (int word = 0; word < 8; ++word) {
        int base = 28 - (word * 4);
        words[word] =
            (static_cast<uint32_t>(scalar[base]) << 24) |
            (static_cast<uint32_t>(scalar[base + 1]) << 16) |
            (static_cast<uint32_t>(scalar[base + 2]) << 8) |
            static_cast<uint32_t>(scalar[base + 3]);
    }
}

__global__ void recode_scalar_signed_nibbles_kernel(
    const unsigned char* private_scalars,
    unsigned int count,
    signed char* out_digits
) {
    unsigned int tid = (blockIdx.x * blockDim.x) + threadIdx.x;
    if (tid >= count) {
        return;
    }

    const unsigned char* scalar = private_scalars + (static_cast<size_t>(tid) * 32);
    signed char* digits = out_digits + (static_cast<size_t>(tid) * 65);
    unsigned char nibbles[64];
    for (int i = 0; i < 32; ++i) {
        unsigned char byte = scalar[31 - i];
        nibbles[2 * i] = static_cast<unsigned char>(byte & 0x0fU);
        nibbles[(2 * i) + 1] = static_cast<unsigned char>((byte >> 4) & 0x0fU);
    }

    int carry = 0;
    for (int i = 0; i < 64; ++i) {
        int digit = static_cast<int>(nibbles[i]) + carry;
        if (digit > 8) {
            digit -= 16;
            carry = 1;
        } else {
            carry = 0;
        }
        digits[i] = static_cast<signed char>(digit);
    }
    digits[64] = static_cast<signed char>(carry);
}

__global__ void initialize_pubkey_buffers_kernel(
    unsigned int count,
    unsigned char* out_pubkeys_xy,
    unsigned char* out_ready_flags
) {
    unsigned int tid = (blockIdx.x * blockDim.x) + threadIdx.x;
    if (tid >= count) {
        return;
    }

    unsigned char* pubkey = out_pubkeys_xy + (static_cast<size_t>(tid) * 64);
    for (int i = 0; i < 64; ++i) {
        pubkey[i] = 0;
    }
    out_ready_flags[tid] = 0;
}

extern "C" int recovery_tool_gpu_cuda_generate_indices(
    unsigned int start_index,
    unsigned int count,
    unsigned int* out_indices
) {
    if (out_indices == nullptr) {
        return -1;
    }
    if (count == 0) {
        return 0;
    }

    unsigned int* device_indices = nullptr;
    cudaError_t alloc_err = cudaMalloc(reinterpret_cast<void**>(&device_indices), count * sizeof(unsigned int));
    if (alloc_err != cudaSuccess) {
        return static_cast<int>(alloc_err);
    }

    constexpr unsigned int block_size = 256;
    unsigned int grid_size = (count + block_size - 1) / block_size;
    fill_indices_kernel<<<grid_size, block_size>>>(start_index, count, device_indices);

    cudaError_t launch_err = cudaGetLastError();
    if (launch_err != cudaSuccess) {
        cudaFree(device_indices);
        return static_cast<int>(launch_err);
    }

    cudaError_t sync_err = cudaDeviceSynchronize();
    if (sync_err != cudaSuccess) {
        cudaFree(device_indices);
        return static_cast<int>(sync_err);
    }

    cudaError_t copy_err = cudaMemcpy(
        out_indices,
        device_indices,
        count * sizeof(unsigned int),
        cudaMemcpyDeviceToHost
    );
    cudaFree(device_indices);
    if (copy_err != cudaSuccess) {
        return static_cast<int>(copy_err);
    }

    return 0;
}

extern "C" int recovery_tool_gpu_cuda_keccak_pubkeys(
    const unsigned char* pubkeys_xy,
    unsigned int count,
    unsigned char* out_hashes
) {
    if (pubkeys_xy == nullptr || out_hashes == nullptr) {
        return -1;
    }
    if (count == 0) {
        return 0;
    }

    unsigned char* device_inputs = nullptr;
    unsigned char* device_outputs = nullptr;
    size_t input_size = static_cast<size_t>(count) * 64;
    size_t output_size = static_cast<size_t>(count) * 32;

    cudaError_t input_alloc_err = cudaMalloc(reinterpret_cast<void**>(&device_inputs), input_size);
    if (input_alloc_err != cudaSuccess) {
        return static_cast<int>(input_alloc_err);
    }

    cudaError_t output_alloc_err = cudaMalloc(reinterpret_cast<void**>(&device_outputs), output_size);
    if (output_alloc_err != cudaSuccess) {
        cudaFree(device_inputs);
        return static_cast<int>(output_alloc_err);
    }

    cudaError_t copy_in_err = cudaMemcpy(
        device_inputs,
        pubkeys_xy,
        input_size,
        cudaMemcpyHostToDevice
    );
    if (copy_in_err != cudaSuccess) {
        cudaFree(device_inputs);
        cudaFree(device_outputs);
        return static_cast<int>(copy_in_err);
    }

    constexpr unsigned int block_size = 256;
    unsigned int grid_size = (count + block_size - 1) / block_size;
    keccak_pubkeys_kernel<<<grid_size, block_size>>>(device_inputs, count, device_outputs);

    cudaError_t launch_err = cudaGetLastError();
    if (launch_err != cudaSuccess) {
        cudaFree(device_inputs);
        cudaFree(device_outputs);
        return static_cast<int>(launch_err);
    }

    cudaError_t sync_err = cudaDeviceSynchronize();
    if (sync_err != cudaSuccess) {
        cudaFree(device_inputs);
        cudaFree(device_outputs);
        return static_cast<int>(sync_err);
    }

    cudaError_t copy_out_err = cudaMemcpy(
        out_hashes,
        device_outputs,
        output_size,
        cudaMemcpyDeviceToHost
    );
    cudaFree(device_inputs);
    cudaFree(device_outputs);
    if (copy_out_err != cudaSuccess) {
        return static_cast<int>(copy_out_err);
    }

    return 0;
}

extern "C" int recovery_tool_gpu_cuda_validate_secp256k1_scalars(
    const unsigned char* private_scalars,
    unsigned int count,
    unsigned char* out_flags
) {
    if (private_scalars == nullptr || out_flags == nullptr) {
        return -1;
    }
    if (count == 0) {
        return 0;
    }

    unsigned char* device_scalars = nullptr;
    unsigned char* device_flags = nullptr;
    size_t scalar_size = static_cast<size_t>(count) * 32;
    size_t flag_size = static_cast<size_t>(count);

    cudaError_t scalar_alloc_err = cudaMalloc(reinterpret_cast<void**>(&device_scalars), scalar_size);
    if (scalar_alloc_err != cudaSuccess) {
        return static_cast<int>(scalar_alloc_err);
    }

    cudaError_t flag_alloc_err = cudaMalloc(reinterpret_cast<void**>(&device_flags), flag_size);
    if (flag_alloc_err != cudaSuccess) {
        cudaFree(device_scalars);
        return static_cast<int>(flag_alloc_err);
    }

    cudaError_t copy_in_err = cudaMemcpy(
        device_scalars,
        private_scalars,
        scalar_size,
        cudaMemcpyHostToDevice
    );
    if (copy_in_err != cudaSuccess) {
        cudaFree(device_scalars);
        cudaFree(device_flags);
        return static_cast<int>(copy_in_err);
    }

    constexpr unsigned int block_size = 256;
    unsigned int grid_size = (count + block_size - 1) / block_size;
    validate_scalars_kernel<<<grid_size, block_size>>>(device_scalars, count, device_flags);

    cudaError_t launch_err = cudaGetLastError();
    if (launch_err != cudaSuccess) {
        cudaFree(device_scalars);
        cudaFree(device_flags);
        return static_cast<int>(launch_err);
    }

    cudaError_t sync_err = cudaDeviceSynchronize();
    if (sync_err != cudaSuccess) {
        cudaFree(device_scalars);
        cudaFree(device_flags);
        return static_cast<int>(sync_err);
    }

    cudaError_t copy_out_err = cudaMemcpy(
        out_flags,
        device_flags,
        flag_size,
        cudaMemcpyDeviceToHost
    );
    cudaFree(device_scalars);
    cudaFree(device_flags);
    if (copy_out_err != cudaSuccess) {
        return static_cast<int>(copy_out_err);
    }

    return 0;
}

extern "C" int recovery_tool_gpu_cuda_expand_secp256k1_scalars(
    const unsigned char* private_scalars,
    unsigned int count,
    unsigned char* out_nibbles
) {
    if (private_scalars == nullptr || out_nibbles == nullptr) {
        return -1;
    }
    if (count == 0) {
        return 0;
    }

    unsigned char* device_scalars = nullptr;
    unsigned char* device_nibbles = nullptr;
    size_t scalar_size = static_cast<size_t>(count) * 32;
    size_t nibble_size = static_cast<size_t>(count) * 64;

    cudaError_t scalar_alloc_err = cudaMalloc(reinterpret_cast<void**>(&device_scalars), scalar_size);
    if (scalar_alloc_err != cudaSuccess) {
        return static_cast<int>(scalar_alloc_err);
    }

    cudaError_t nibble_alloc_err = cudaMalloc(reinterpret_cast<void**>(&device_nibbles), nibble_size);
    if (nibble_alloc_err != cudaSuccess) {
        cudaFree(device_scalars);
        return static_cast<int>(nibble_alloc_err);
    }

    cudaError_t copy_in_err = cudaMemcpy(
        device_scalars,
        private_scalars,
        scalar_size,
        cudaMemcpyHostToDevice
    );
    if (copy_in_err != cudaSuccess) {
        cudaFree(device_scalars);
        cudaFree(device_nibbles);
        return static_cast<int>(copy_in_err);
    }

    constexpr unsigned int block_size = 256;
    unsigned int grid_size = (count + block_size - 1) / block_size;
    expand_scalar_nibbles_kernel<<<grid_size, block_size>>>(device_scalars, count, device_nibbles);

    cudaError_t launch_err = cudaGetLastError();
    if (launch_err != cudaSuccess) {
        cudaFree(device_scalars);
        cudaFree(device_nibbles);
        return static_cast<int>(launch_err);
    }

    cudaError_t sync_err = cudaDeviceSynchronize();
    if (sync_err != cudaSuccess) {
        cudaFree(device_scalars);
        cudaFree(device_nibbles);
        return static_cast<int>(sync_err);
    }

    cudaError_t copy_out_err = cudaMemcpy(
        out_nibbles,
        device_nibbles,
        nibble_size,
        cudaMemcpyDeviceToHost
    );
    cudaFree(device_scalars);
    cudaFree(device_nibbles);
    if (copy_out_err != cudaSuccess) {
        return static_cast<int>(copy_out_err);
    }

    return 0;
}

extern "C" int recovery_tool_gpu_cuda_expand_secp256k1_scalar_words(
    const unsigned char* private_scalars,
    unsigned int count,
    uint32_t* out_words
) {
    if (private_scalars == nullptr || out_words == nullptr) {
        return -1;
    }
    if (count == 0) {
        return 0;
    }

    unsigned char* device_scalars = nullptr;
    uint32_t* device_words = nullptr;
    size_t scalar_size = static_cast<size_t>(count) * 32;
    size_t word_size = static_cast<size_t>(count) * 8 * sizeof(uint32_t);

    cudaError_t scalar_alloc_err = cudaMalloc(reinterpret_cast<void**>(&device_scalars), scalar_size);
    if (scalar_alloc_err != cudaSuccess) {
        return static_cast<int>(scalar_alloc_err);
    }

    cudaError_t word_alloc_err = cudaMalloc(reinterpret_cast<void**>(&device_words), word_size);
    if (word_alloc_err != cudaSuccess) {
        cudaFree(device_scalars);
        return static_cast<int>(word_alloc_err);
    }

    cudaError_t copy_in_err = cudaMemcpy(
        device_scalars,
        private_scalars,
        scalar_size,
        cudaMemcpyHostToDevice
    );
    if (copy_in_err != cudaSuccess) {
        cudaFree(device_scalars);
        cudaFree(device_words);
        return static_cast<int>(copy_in_err);
    }

    constexpr unsigned int block_size = 256;
    unsigned int grid_size = (count + block_size - 1) / block_size;
    expand_scalar_words_kernel<<<grid_size, block_size>>>(device_scalars, count, device_words);

    cudaError_t launch_err = cudaGetLastError();
    if (launch_err != cudaSuccess) {
        cudaFree(device_scalars);
        cudaFree(device_words);
        return static_cast<int>(launch_err);
    }

    cudaError_t sync_err = cudaDeviceSynchronize();
    if (sync_err != cudaSuccess) {
        cudaFree(device_scalars);
        cudaFree(device_words);
        return static_cast<int>(sync_err);
    }

    cudaError_t copy_out_err = cudaMemcpy(
        out_words,
        device_words,
        word_size,
        cudaMemcpyDeviceToHost
    );
    cudaFree(device_scalars);
    cudaFree(device_words);
    if (copy_out_err != cudaSuccess) {
        return static_cast<int>(copy_out_err);
    }

    return 0;
}

extern "C" int recovery_tool_gpu_cuda_recode_secp256k1_signed_nibbles(
    const unsigned char* private_scalars,
    unsigned int count,
    signed char* out_digits
) {
    if (private_scalars == nullptr || out_digits == nullptr) {
        return -1;
    }
    if (count == 0) {
        return 0;
    }

    unsigned char* device_scalars = nullptr;
    signed char* device_digits = nullptr;
    size_t scalar_size = static_cast<size_t>(count) * 32;
    size_t digit_size = static_cast<size_t>(count) * 65;

    cudaError_t scalar_alloc_err = cudaMalloc(reinterpret_cast<void**>(&device_scalars), scalar_size);
    if (scalar_alloc_err != cudaSuccess) {
        return static_cast<int>(scalar_alloc_err);
    }

    cudaError_t digit_alloc_err = cudaMalloc(reinterpret_cast<void**>(&device_digits), digit_size);
    if (digit_alloc_err != cudaSuccess) {
        cudaFree(device_scalars);
        return static_cast<int>(digit_alloc_err);
    }

    cudaError_t copy_in_err = cudaMemcpy(
        device_scalars,
        private_scalars,
        scalar_size,
        cudaMemcpyHostToDevice
    );
    if (copy_in_err != cudaSuccess) {
        cudaFree(device_scalars);
        cudaFree(device_digits);
        return static_cast<int>(copy_in_err);
    }

    constexpr unsigned int block_size = 256;
    unsigned int grid_size = (count + block_size - 1) / block_size;
    recode_scalar_signed_nibbles_kernel<<<grid_size, block_size>>>(device_scalars, count, device_digits);

    cudaError_t launch_err = cudaGetLastError();
    if (launch_err != cudaSuccess) {
        cudaFree(device_scalars);
        cudaFree(device_digits);
        return static_cast<int>(launch_err);
    }

    cudaError_t sync_err = cudaDeviceSynchronize();
    if (sync_err != cudaSuccess) {
        cudaFree(device_scalars);
        cudaFree(device_digits);
        return static_cast<int>(sync_err);
    }

    cudaError_t copy_out_err = cudaMemcpy(
        out_digits,
        device_digits,
        digit_size,
        cudaMemcpyDeviceToHost
    );
    cudaFree(device_scalars);
    cudaFree(device_digits);
    if (copy_out_err != cudaSuccess) {
        return static_cast<int>(copy_out_err);
    }

    return 0;
}

extern "C" int recovery_tool_gpu_cuda_initialize_secp256k1_pubkey_buffers(
    unsigned int count,
    unsigned char* out_pubkeys_xy,
    unsigned char* out_ready_flags
) {
    if (out_pubkeys_xy == nullptr || out_ready_flags == nullptr) {
        return -1;
    }
    if (count == 0) {
        return 0;
    }

    unsigned char* device_pubkeys = nullptr;
    unsigned char* device_flags = nullptr;
    size_t pubkey_size = static_cast<size_t>(count) * 64;
    size_t flag_size = static_cast<size_t>(count);

    cudaError_t pubkey_alloc_err = cudaMalloc(reinterpret_cast<void**>(&device_pubkeys), pubkey_size);
    if (pubkey_alloc_err != cudaSuccess) {
        return static_cast<int>(pubkey_alloc_err);
    }

    cudaError_t flag_alloc_err = cudaMalloc(reinterpret_cast<void**>(&device_flags), flag_size);
    if (flag_alloc_err != cudaSuccess) {
        cudaFree(device_pubkeys);
        return static_cast<int>(flag_alloc_err);
    }

    constexpr unsigned int block_size = 256;
    unsigned int grid_size = (count + block_size - 1) / block_size;
    initialize_pubkey_buffers_kernel<<<grid_size, block_size>>>(count, device_pubkeys, device_flags);

    cudaError_t launch_err = cudaGetLastError();
    if (launch_err != cudaSuccess) {
        cudaFree(device_pubkeys);
        cudaFree(device_flags);
        return static_cast<int>(launch_err);
    }

    cudaError_t sync_err = cudaDeviceSynchronize();
    if (sync_err != cudaSuccess) {
        cudaFree(device_pubkeys);
        cudaFree(device_flags);
        return static_cast<int>(sync_err);
    }

    cudaError_t pubkey_copy_err = cudaMemcpy(
        out_pubkeys_xy,
        device_pubkeys,
        pubkey_size,
        cudaMemcpyDeviceToHost
    );
    if (pubkey_copy_err != cudaSuccess) {
        cudaFree(device_pubkeys);
        cudaFree(device_flags);
        return static_cast<int>(pubkey_copy_err);
    }

    cudaError_t flag_copy_err = cudaMemcpy(
        out_ready_flags,
        device_flags,
        flag_size,
        cudaMemcpyDeviceToHost
    );
    cudaFree(device_pubkeys);
    cudaFree(device_flags);
    if (flag_copy_err != cudaSuccess) {
        return static_cast<int>(flag_copy_err);
    }

    return 0;
}

extern "C" int recovery_tool_gpu_cuda_secp256k1_pubkeys(
    const unsigned char* private_scalars,
    unsigned int count,
    unsigned char* out_pubkeys_xy
) {
    if (private_scalars == nullptr || out_pubkeys_xy == nullptr) {
        return -1;
    }
    if (count == 0) {
        return 0;
    }

    unsigned char* device_scalars = nullptr;
    unsigned char* device_pubkeys = nullptr;
    size_t scalar_size = static_cast<size_t>(count) * 32;
    size_t pubkey_size = static_cast<size_t>(count) * 64;

    cudaError_t scalar_alloc_err = cudaMalloc(reinterpret_cast<void**>(&device_scalars), scalar_size);
    if (scalar_alloc_err != cudaSuccess) {
        return static_cast<int>(scalar_alloc_err);
    }

    cudaError_t pubkey_alloc_err = cudaMalloc(reinterpret_cast<void**>(&device_pubkeys), pubkey_size);
    if (pubkey_alloc_err != cudaSuccess) {
        cudaFree(device_scalars);
        return static_cast<int>(pubkey_alloc_err);
    }

    cudaError_t copy_in_err = cudaMemcpy(
        device_scalars,
        private_scalars,
        scalar_size,
        cudaMemcpyHostToDevice
    );
    if (copy_in_err != cudaSuccess) {
        cudaFree(device_scalars);
        cudaFree(device_pubkeys);
        return static_cast<int>(copy_in_err);
    }

    constexpr unsigned int block_size = 128;
    unsigned int grid_size = (count + block_size - 1) / block_size;
    secp256k1_pubkeys_kernel<<<grid_size, block_size>>>(device_scalars, count, device_pubkeys);

    cudaError_t launch_err = cudaGetLastError();
    if (launch_err != cudaSuccess) {
        cudaFree(device_scalars);
        cudaFree(device_pubkeys);
        return static_cast<int>(launch_err);
    }

    cudaError_t sync_err = cudaDeviceSynchronize();
    if (sync_err != cudaSuccess) {
        cudaFree(device_scalars);
        cudaFree(device_pubkeys);
        return static_cast<int>(sync_err);
    }

    cudaError_t copy_out_err = cudaMemcpy(
        out_pubkeys_xy,
        device_pubkeys,
        pubkey_size,
        cudaMemcpyDeviceToHost
    );
    cudaFree(device_scalars);
    cudaFree(device_pubkeys);
    if (copy_out_err != cudaSuccess) {
        return static_cast<int>(copy_out_err);
    }

    return 0;
}
