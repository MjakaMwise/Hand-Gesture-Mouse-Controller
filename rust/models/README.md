# Models

These are Google MediaPipe's hand tracking models, licensed under
[Apache 2.0](https://www.apache.org/licenses/LICENSE-2.0). They were taken from the
`mediapipe==0.10.20` Python package and converted from TensorFlow Lite to ONNX:

```bash
python -m tf2onnx.convert --opset 13 --tflite mediapipe/modules/palm_detection/palm_detection_full.tflite --output palm_detection_full.onnx
python -m tf2onnx.convert --opset 13 --tflite mediapipe/modules/hand_landmark/hand_landmark_full.tflite --output hand_landmark_full.onnx
```

The photos in `tests/data` are adapted from MediaPipe's test images (also Apache 2.0).
