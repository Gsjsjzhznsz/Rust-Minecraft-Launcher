/*
 * Minimal SPIRV-Tools C API stub for Quartz iOS (MC 26.4+ RenderPearl).
 *
 * MC 26.4's PipelineValidator.validateSPIRV calls LWJGL's org.lwjgl.util.shaderc.SPV,
 * which looks up SPIRV-Tools C API functions (spvSoftwareVersionString, spvContextCreate,
 * spvValidateBinary, etc.). The bundled iOS libshaderc_impl.dylib only exports shaderc_*
 * entry points, causing SPV$Functions.<clinit> to fail with NullPointerException.
 *
 * This dylib exports the complete SPV and SPVOptimizer symbol sets required by LWJGL 3.4.1,
 * accepting valid SPIR-V from shaderc without blocking shader compilation on iOS.
 */

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#define SPV_EXPORT __attribute__((visibility("default")))

typedef int spv_result_t;
#define SPV_SUCCESS 0

typedef struct spv_binary_t {
    uint32_t *code;
    size_t wordCount;
} spv_binary_t;

typedef struct spv_text_t {
    const char *str;
    size_t length;
} spv_text_t;

typedef struct spv_position_t {
    size_t line;
    size_t column;
    size_t index;
} spv_position_t;

typedef struct spv_diagnostic_t {
    spv_position_t position;
    char *error;
    bool isTextSource;
} spv_diagnostic_t;

static int g_dummy_handle = 1;

/* ---- Version & target env ---- */

SPV_EXPORT const char *spvSoftwareVersionString(void) {
    return "SPIRV-Tools v2025.1 (Quartz iOS stub)";
}

SPV_EXPORT const char *spvSoftwareVersionDetailsString(void) {
    return "SPIRV-Tools stub for Quartz iOS";
}

SPV_EXPORT const char *spvTargetEnvDescription(int env) {
    (void)env;
    return "Vulkan 1.2";
}

SPV_EXPORT bool spvParseTargetEnv(const char *s, int *env) {
    (void)s;
    if (env) *env = 0;
    return true;
}

SPV_EXPORT bool spvParseVulkanEnv(uint32_t vulkan_ver, uint32_t spirv_ver, int *env) {
    (void)vulkan_ver;
    (void)spirv_ver;
    if (env) *env = 0;
    return true;
}

/* ---- Context ---- */

SPV_EXPORT void *spvContextCreate(int env) {
    (void)env;
    return &g_dummy_handle;
}

SPV_EXPORT void spvContextDestroy(void *context) {
    (void)context;
}

/* ---- Validator options ---- */

SPV_EXPORT void *spvValidatorOptionsCreate(void) {
    return &g_dummy_handle;
}

SPV_EXPORT void spvValidatorOptionsDestroy(void *options) {
    (void)options;
}

SPV_EXPORT void spvValidatorOptionsSetUniversalLimit(void *options, int limit_type, uint32_t limit) {
    (void)options; (void)limit_type; (void)limit;
}

SPV_EXPORT void spvValidatorOptionsSetRelaxStoreStruct(void *options, bool val) {
    (void)options; (void)val;
}

SPV_EXPORT void spvValidatorOptionsSetRelaxLogicalPointer(void *options, bool val) {
    (void)options; (void)val;
}

SPV_EXPORT void spvValidatorOptionsSetBeforeHlslLegalization(void *options, bool val) {
    (void)options; (void)val;
}

SPV_EXPORT void spvValidatorOptionsSetRelaxBlockLayout(void *options, bool val) {
    (void)options; (void)val;
}

SPV_EXPORT void spvValidatorOptionsSetUniformBufferStandardLayout(void *options, bool val) {
    (void)options; (void)val;
}

SPV_EXPORT void spvValidatorOptionsSetScalarBlockLayout(void *options, bool val) {
    (void)options; (void)val;
}

SPV_EXPORT void spvValidatorOptionsSetWorkgroupScalarBlockLayout(void *options, bool val) {
    (void)options; (void)val;
}

SPV_EXPORT void spvValidatorOptionsSetSkipBlockLayout(void *options, bool val) {
    (void)options; (void)val;
}

SPV_EXPORT void spvValidatorOptionsSetAllowLocalSizeId(void *options, bool val) {
    (void)options; (void)val;
}

SPV_EXPORT void spvValidatorOptionsSetAllowOffsetTextureOperand(void *options, bool val) {
    (void)options; (void)val;
}

SPV_EXPORT void spvValidatorOptionsSetAllowVulkan32BitBitwise(void *options, bool val) {
    (void)options; (void)val;
}

SPV_EXPORT void spvValidatorOptionsSetFriendlyNames(void *options, bool val) {
    (void)options; (void)val;
}

/* ---- Optimizer options ---- */

SPV_EXPORT void *spvOptimizerOptionsCreate(void) {
    return &g_dummy_handle;
}

SPV_EXPORT void spvOptimizerOptionsDestroy(void *options) {
    (void)options;
}

SPV_EXPORT void spvOptimizerOptionsSetRunValidator(void *options, bool val) {
    (void)options; (void)val;
}

SPV_EXPORT void spvOptimizerOptionsSetValidatorOptions(void *options, void *val) {
    (void)options; (void)val;
}

SPV_EXPORT void spvOptimizerOptionsSetMaxIdBound(void *options, uint32_t val) {
    (void)options; (void)val;
}

SPV_EXPORT void spvOptimizerOptionsSetPreserveBindings(void *options, bool val) {
    (void)options; (void)val;
}

SPV_EXPORT void spvOptimizerOptionsSetPreserveSpecConstants(void *options, bool val) {
    (void)options; (void)val;
}

/* ---- Reducer options ---- */

SPV_EXPORT void *spvReducerOptionsCreate(void) {
    return &g_dummy_handle;
}

SPV_EXPORT void spvReducerOptionsDestroy(void *options) {
    (void)options;
}

SPV_EXPORT void spvReducerOptionsSetStepLimit(void *options, uint32_t step_limit) {
    (void)options; (void)step_limit;
}

SPV_EXPORT void spvReducerOptionsSetFailOnValidationError(void *options, bool fail) {
    (void)options; (void)fail;
}

SPV_EXPORT void spvReducerOptionsSetTargetFunction(void *options, uint32_t target_function) {
    (void)options; (void)target_function;
}

/* ---- Fuzzer options ---- */

SPV_EXPORT void *spvFuzzerOptionsCreate(void) {
    return &g_dummy_handle;
}

SPV_EXPORT void spvFuzzerOptionsDestroy(void *options) {
    (void)options;
}

SPV_EXPORT void spvFuzzerOptionsEnableReplayValidation(void *options) {
    (void)options;
}

SPV_EXPORT void spvFuzzerOptionsSetRandomSeed(void *options, uint32_t seed) {
    (void)options; (void)seed;
}

SPV_EXPORT void spvFuzzerOptionsSetReplayRange(void *options, int32_t range) {
    (void)options; (void)range;
}

SPV_EXPORT void spvFuzzerOptionsSetShrinkerStepLimit(void *options, uint32_t limit) {
    (void)options; (void)limit;
}

SPV_EXPORT void spvFuzzerOptionsEnableFuzzerPassValidation(void *options) {
    (void)options;
}

SPV_EXPORT void spvFuzzerOptionsEnableAllPasses(void *options) {
    (void)options;
}

/* ---- Text / Binary / Validation ---- */

SPV_EXPORT spv_result_t spvTextToBinary(
        const void *context, const char *text, size_t length,
        spv_binary_t **pBinary, spv_diagnostic_t **pDiagnostic) {
    (void)context; (void)text; (void)length;
    if (pBinary) *pBinary = NULL;
    if (pDiagnostic) *pDiagnostic = NULL;
    return SPV_SUCCESS;
}

SPV_EXPORT spv_result_t spvTextToBinaryWithOptions(
        const void *context, const char *text, size_t length, uint32_t options,
        spv_binary_t **pBinary, spv_diagnostic_t **pDiagnostic) {
    (void)options;
    return spvTextToBinary(context, text, length, pBinary, pDiagnostic);
}

SPV_EXPORT void spvTextDestroy(spv_text_t *text) {
    if (!text) return;
    free((void *)text->str);
    free(text);
}

SPV_EXPORT spv_result_t spvBinaryToText(
        const void *context, const uint32_t *binary, size_t word_count, uint32_t options,
        spv_text_t **pText, spv_diagnostic_t **pDiagnostic) {
    (void)context; (void)binary; (void)word_count; (void)options;
    if (pDiagnostic) *pDiagnostic = NULL;
    if (pText) {
        spv_text_t *t = (spv_text_t *)calloc(1, sizeof(spv_text_t));
        if (t) {
            char *s = (char *)calloc(1, 1);
            t->str = s;
            t->length = 0;
        }
        *pText = t;
    }
    return SPV_SUCCESS;
}

SPV_EXPORT void spvBinaryDestroy(spv_binary_t *binary) {
    if (!binary) return;
    free(binary->code);
    free(binary);
}

SPV_EXPORT spv_result_t spvValidate(
        const void *context, const spv_binary_t *binary, spv_diagnostic_t **pDiagnostic) {
    (void)context; (void)binary;
    if (pDiagnostic) *pDiagnostic = NULL;
    return SPV_SUCCESS;
}

SPV_EXPORT spv_result_t spvValidateWithOptions(
        const void *context, const void *options, const spv_binary_t *binary,
        spv_diagnostic_t **pDiagnostic) {
    (void)context; (void)options; (void)binary;
    if (pDiagnostic) *pDiagnostic = NULL;
    return SPV_SUCCESS;
}

SPV_EXPORT spv_result_t spvValidateBinary(
        const void *context, const uint32_t *words, size_t num_words,
        spv_diagnostic_t **pDiagnostic) {
    (void)context; (void)words; (void)num_words;
    if (pDiagnostic) *pDiagnostic = NULL;
    return SPV_SUCCESS;
}

/* ---- Diagnostics & Parsing ---- */

SPV_EXPORT spv_diagnostic_t *spvDiagnosticCreate(const spv_position_t *position, const char *message) {
    spv_diagnostic_t *d = (spv_diagnostic_t *)calloc(1, sizeof(spv_diagnostic_t));
    if (!d) return NULL;
    if (position) d->position = *position;
    if (message) d->error = strdup(message);
    return d;
}

SPV_EXPORT void spvDiagnosticDestroy(spv_diagnostic_t *diagnostic) {
    if (!diagnostic) return;
    free(diagnostic->error);
    free(diagnostic);
}

SPV_EXPORT spv_result_t spvDiagnosticPrint(const spv_diagnostic_t *diagnostic) {
    (void)diagnostic;
    return SPV_SUCCESS;
}

SPV_EXPORT const char *spvOpcodeString(uint32_t opcode) {
    (void)opcode;
    return "OpNop";
}

SPV_EXPORT spv_result_t spvBinaryParse(
        const void *context, void *user_data, const uint32_t *words, size_t num_words,
        void *parsed_header, void *parsed_instruction, spv_diagnostic_t **pDiagnostic) {
    (void)context; (void)user_data; (void)words; (void)num_words;
    (void)parsed_header; (void)parsed_instruction;
    if (pDiagnostic) *pDiagnostic = NULL;
    return SPV_SUCCESS;
}

/* ---- SPVOptimizer ---- */

SPV_EXPORT void *spvOptimizerCreate(int env) {
    (void)env;
    return &g_dummy_handle;
}

SPV_EXPORT void spvOptimizerDestroy(void *optimizer) {
    (void)optimizer;
}

SPV_EXPORT void spvOptimizerSetMessageConsumer(void *optimizer, void *consumer) {
    (void)optimizer; (void)consumer;
}

SPV_EXPORT void spvOptimizerRegisterLegalizationPasses(void *optimizer) {
    (void)optimizer;
}

SPV_EXPORT void spvOptimizerRegisterPerformancePasses(void *optimizer) {
    (void)optimizer;
}

SPV_EXPORT void spvOptimizerRegisterSizePasses(void *optimizer) {
    (void)optimizer;
}

SPV_EXPORT bool spvOptimizerRegisterPassFromFlag(void *optimizer, const char *flag) {
    (void)optimizer; (void)flag;
    return true;
}

SPV_EXPORT bool spvOptimizerRegisterPassesFromFlags(void *optimizer, const char **flags, size_t count) {
    (void)optimizer; (void)flags; (void)count;
    return true;
}

SPV_EXPORT bool spvOptimizerRegisterPassesFromFlagsWhilePreservingTheInterface(
        void *optimizer, const char **flags, size_t count) {
    (void)optimizer; (void)flags; (void)count;
    return true;
}

SPV_EXPORT spv_result_t spvOptimizerRun(
        const void *optimizer, const uint32_t *original_binary, size_t original_binary_size,
        spv_binary_t **optimized_binary, const void *opt_options) {
    (void)optimizer; (void)opt_options;
    if (!optimized_binary) return SPV_SUCCESS;
    spv_binary_t *out = (spv_binary_t *)calloc(1, sizeof(spv_binary_t));
    if (!out) {
        *optimized_binary = NULL;
        return -5; /* SPV_ERROR_OUT_OF_MEMORY */
    }
    if (original_binary && original_binary_size > 0) {
        out->code = (uint32_t *)malloc(original_binary_size * sizeof(uint32_t));
        if (out->code) {
            memcpy(out->code, original_binary, original_binary_size * sizeof(uint32_t));
            out->wordCount = original_binary_size;
        }
    }
    *optimized_binary = out;
    return SPV_SUCCESS;
}
