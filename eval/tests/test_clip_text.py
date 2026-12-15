import pytest

from eval.methods import clip

pytestmark = pytest.mark.skipif(not (clip.DIR / "onnx" / "text_model_int8.onnx").exists(), reason="CLIP weights not fetched (python -m eval.fetch_clip)")


def test_long_instruction_embeds_instead_of_overflowing_the_text_model():
    e = clip.embed_text("click the " + "very long button name " * 100)
    assert e.shape == (512,)


def test_truncation_keeps_the_end_token_last_and_leaves_short_phrases_alone():
    _, _, tok = clip._load()
    short = tok.encode("an icon of save").ids
    assert len(short) < clip.MAX_TOKENS
    long = tok.encode("an icon of " + "very long button name " * 100).ids
    assert len(long) == clip.MAX_TOKENS and long[-1] == max(long)
    tok.no_truncation()
    try:
        assert tok.encode("an icon of save").ids == short
    finally:
        tok.enable_truncation(max_length=clip.MAX_TOKENS)
