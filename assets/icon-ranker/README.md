# Icon ranker weights

`ranker.npz` (2 MB) re-ranks the icon detector's candidate boxes for a control name: small residual adapters on the frozen CLIP
ViT-B/32 image and text encoders (numpy at runtime, see `eval/methods/ranker.py`).

It was trained by this project on 8,000 widgets from Widget Captioning (CC BY 4.0, see `NOTICE`) with `notebooks/train_icon_ranker.py`
(also as a Colab notebook). It is an adapted derivative of that data. No ScreenSpot or window-crop benchmark data was used for training.

`python -m eval.fetch_models` copies it to `models/icon-ranker/`, where the sidecar reads it.
