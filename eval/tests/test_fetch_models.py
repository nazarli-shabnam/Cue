import re
from pathlib import Path

from eval import fetch_clip, fetch_models
from eval.fetch_models import REQUIRED, missing

REPO = Path(__file__).resolve().parents[2]


def make(models: Path, parts):
    for p in parts:
        for f in REQUIRED[p]:
            (models / f).parent.mkdir(parents=True, exist_ok=True)
            (models / f).write_bytes(b"x")


def test_missing_lists_parts_with_absent_or_empty_files(tmp_path):
    assert missing(tmp_path) == ["clip", "ranker", "detector"]
    make(tmp_path, ["clip", "ranker"])
    assert missing(tmp_path) == ["detector"]
    (tmp_path / REQUIRED["ranker"][0]).write_bytes(b"")
    assert missing(tmp_path) == ["ranker", "detector"]
    make(tmp_path, ["ranker", "detector"])
    assert missing(tmp_path) == []


def test_skip_detector_is_a_clean_exit_when_everything_else_is_there(tmp_path):
    make(tmp_path, ["clip", "ranker"])
    assert fetch_models.main(["--models-dir", str(tmp_path), "--skip-detector"]) == 0


def test_ranker_is_copied_from_the_tracked_asset(tmp_path):
    assert fetch_models.RANKER_SRC.is_file()
    fetch_models.copy_ranker(tmp_path)
    assert (tmp_path / REQUIRED["ranker"][0]).read_bytes() == fetch_models.RANKER_SRC.read_bytes()


def test_clip_download_leaves_out_the_fp32_vision_model_by_default():
    assert "onnx/vision_model.onnx" not in fetch_clip.patterns()
    assert "onnx/vision_model.onnx" in fetch_clip.patterns(full=True)
    for f in REQUIRED["clip"]:
        assert f.split("clip-vit-b32/")[1] in fetch_clip.patterns()


def test_build_script_stages_exactly_the_required_files():
    text = (REPO / "ml-sidecar" / "build.ps1").read_text(encoding="utf-8")
    staged = set(re.findall(r"'([a-z0-9-]+\\[^']+)'", text.split("$weights = @(")[1].split(")")[0]))
    assert {f.replace("/", "\\") for fs in REQUIRED.values() for f in fs} == staged
