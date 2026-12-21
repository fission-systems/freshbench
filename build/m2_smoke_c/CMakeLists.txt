# The image check of image-c.yml (build/m2_qualify.py smoke): one tiny C program, built by the
# image's build_project at O0 with every compiler on every architecture of m2-c.
cmake_minimum_required(VERSION 3.16)
project(m2_smoke_c C)
add_executable(m2_smoke_c main.c)
