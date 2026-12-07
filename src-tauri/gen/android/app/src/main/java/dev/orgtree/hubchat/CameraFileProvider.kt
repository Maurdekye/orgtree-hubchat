package dev.orgtree.hubchat

import androidx.core.content.FileProvider

/**
 * Dedicated FileProvider exposing only cacheDir/camera/ (res/xml/camera_paths.xml)
 * under ${applicationId}.camera so camera grants never share the legacy broad fileprovider.
 */
class CameraFileProvider : FileProvider()
