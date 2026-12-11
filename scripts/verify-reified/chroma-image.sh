# The ChromaDB image of the live legs of the VectorDB spaces (decisions 61 and 162).
# chroma-live.sh and node-cli-examples.sh source this file. The digest pins the image, so each
# live run starts the same server. docker/shard.yml stays as on ca-canary (decision 162).
CHROMA_IMAGE="chromadb/chroma@sha256:1e0b73a187a28757c572acba508c46f48c9e8b0acaf5c20e6d95cdedce1acdf6"
