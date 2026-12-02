# Run inside `devbox shell`: cargo, rustfmt, clippy and the musl target come from devbox's
# init hook.

# 77 is automake's skip status: the stage prints SKIPPED and keeps exit 0.

SHELL := /usr/bin/nice
.SHELLFLAGS := -n 15 /bin/bash -eu -o pipefail -c
.DEFAULT_GOAL := check

STAGES := fmt clippy audit test frames bench gate toolchain sandbox evals no-relink release

.PHONY: check $(STAGES) frame frame-update sandbox-tier release-tier gate-tier toolchain-tier

check:
	@for stage in $(STAGES); do \
		$(MAKE) --no-print-directory $$stage || exit 1; \
	done

define stage
@if $(2); then printf 'check: $(1) ... ok\n'; else printf 'check: $(1) ... FAIL\n'; exit 1; fi
endef

define skippable
@status=0; $(2) || status=$$?; \
  case $$status in \
    0)  printf 'check: $(1) ... ok\n' ;; \
    77) printf 'check: $(1) ... SKIPPED\n' ;; \
    *)  printf 'check: $(1) ... FAIL\n'; exit 1 ;; \
  esac
endef

fmt:
	$(call stage,fmt,cargo fmt --all --check)

clippy:
	$(call stage,clippy,cargo clippy --all-targets -- -D warnings)

audit:
	$(call stage,audit,bash scripts/audit.sh .)

test:
	$(call stage,test,cargo test --workspace)

# One thread keeps two runs' fixture lines in one order; `--nocapture` lets each fixture's own
# `check: frame ... ok` line through.
frames:
	$(call stage,frames,cargo test -p sindri --test frames -- --nocapture --test-threads=1)

# `SINDRI_FRAME` picks the frame to print, never what is compared. A frame test is named after
# its fixture with the dashes underscored.
frame:
	$(if $(F),,$(error make frame needs F=<frame>-<cols>x<rows>, e.g. F=boot-120x40))
	@SINDRI_FRAME=$(F) cargo test -q -p sindri --test frames -- --nocapture $(subst -,_,$(F))

# `INSTA_UPDATE=force` is insta's bless switch; `cargo insta` is not installed here.
frame-update:
	$(if $(F),,$(error make frame-update needs F=<frame>-<cols>x<rows>, e.g. F=boot-120x40))
	INSTA_UPDATE=force cargo test -q -p sindri --test frames -- $(subst -,_,$(F))

bench:
	$(call stage,bench,cargo test -p sindri-core --test wording_bench -- --nocapture)

gate:
	$(call stage,gate-test,bash scripts/check-probe-test.sh)
	$(call skippable,gate,bash scripts/check-probe.sh)

gate-tier:
	$(call skippable,gate,bash scripts/check-probe.sh)

toolchain:
	$(call skippable,toolchain-test,bash scripts/toolchain-probe-test.sh)
	$(call skippable,toolchain,bash scripts/toolchain-probe.sh)

toolchain-tier:
	$(call skippable,toolchain,bash scripts/toolchain-probe.sh)

sandbox:
	$(call stage,sandbox-test,bash scripts/sandbox-probe-test.sh)
	$(call skippable,sandbox,bash scripts/sandbox-probe.sh)

sandbox-tier:
	$(call skippable,sandbox,bash scripts/sandbox-probe.sh)

# Every eval test is `#[ignore]`d: `make test` compiles them and judges none, so the stage
# below owns them.

# No golden for the mermaid corpus: labels are measured against the fonts the machine has.
EVALS := cargo test -p sindri-core --test eval_wire -- --ignored --nocapture && \
         cargo test -p sindri-core --test eval_redaction -- --ignored --nocapture && \
         cargo test -p sindri --test eval_doctor -- --ignored --nocapture && \
         cargo test -p sindri --test eval_mermaid -- --ignored --nocapture

evals:
	$(call stage,evals,$(EVALS))

no-relink:
	$(call stage,no-relink,bash scripts/no-relink-proof.sh)

# Only bwrap is skippable, when the kernel forbids unprivileged user namespaces; a musl link
# that fails stays a FAIL.
release:
	$(call stage,release-test,bash scripts/release-probe-test.sh)
	$(call skippable,release,bash scripts/release-probe.sh)

release-tier:
	$(call skippable,release,bash scripts/release-probe.sh)
