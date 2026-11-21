import numpy as np

from eval.methods import ranker


def test_zero_adapter_keeps_the_embedding_direction_and_unit_length():
    x = np.random.default_rng(0).normal(size=(5, 512)).astype(np.float32)
    x /= np.linalg.norm(x, axis=1, keepdims=True)
    y = ranker._adapt(x, np.zeros((512, 512), np.float32))
    assert np.allclose(y, x, atol=1e-6)


def test_adapter_is_residual_and_renormalized():
    x = np.eye(2, 512, dtype=np.float32)
    w = np.zeros((512, 512), np.float32)
    w[0, 1] = 1.0  # maps axis 0 into axis 1
    y = ranker._adapt(x, w)
    assert np.allclose(np.linalg.norm(y, axis=1), 1.0, atol=1e-6)
    assert np.allclose(y[0], [1 / np.sqrt(2), 1 / np.sqrt(2)] + [0] * 510, atol=1e-6)
