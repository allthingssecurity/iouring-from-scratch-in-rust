#!/bin/sh
# Create the lab VM.  The defaults stay inside Google's always-free tier:
# one e2-micro with a standard (not balanced or SSD) disk of at most 30 GB.
# Usage: ./free-vm.sh NAME [MACHINE]
#   MACHINE e2-standard-2 makes a measuring VM (not free: see chapter 2).
set -e
. "$(dirname "$0")/env.sh"
NAME=${1:?usage: free-vm.sh NAME [MACHINE]}
gcloud compute instances create "$NAME" --project="$PROJECT" --zone="$ZONE" \
  --machine-type="${2:-e2-micro}" \
  --image-family="$IMAGE_FAMILY" --image-project="$IMAGE_PROJECT" \
  --boot-disk-size=30GB --boot-disk-type=pd-standard
