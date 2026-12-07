#!/bin/bash
# EC2 "User data": prepares a fresh Ubuntu server for deploys. Runs once, on first boot.
set -eux
apt-get update
apt-get install -y docker.io docker-compose-v2 git curl
systemctl enable --now docker
usermod -aG docker ubuntu
snap install aws-cli --classic
git clone https://github.com/tajbaba999/unified-llm.git /opt/unified-llm