#pragma once
// Inspect directory structure only. No library loading or changes to selection.
int quartzScanRuntimes(const char *documents, void (*report)(const char *));
