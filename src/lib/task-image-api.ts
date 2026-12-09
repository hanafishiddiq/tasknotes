import { invoke } from "./invoke";
import type { ImageSource } from "./task-image-node";

/** The kinds the core keeps; anything else is refused before it is sent. */
export const IMAGE_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/** An image's description as the core answers it. */
export interface TaskImage {
  id: string;
  taskId: string;
  mediaType: string;
  size: number;
  createdAt: number;
}

/** Drawn images by id, kept for the window's life: an image never changes. */
const urls = new Map<string, Promise<string>>();

/** A URL for a kept image, read from the core once. */
function storedImageUrl(id: string): Promise<string> {
  let url = urls.get(id);
  if (!url) {
    url = invoke<ArrayBuffer>("read_task_image", { id })
      .then((bytes) => URL.createObjectURL(new Blob([bytes])));
    url.catch(() => urls.delete(id));
    urls.set(id, url);
  }
  return url;
}

/** The images of one Task's notes, through the core: sent and read as raw bytes. */
export function taskImageSource(taskId: string): ImageSource {
  return {
    url: storedImageUrl,
    add: async (file) => {
      if (!IMAGE_TYPES.includes(file.type)) throw new Error("Images must be PNG, JPEG, GIF or WebP, up to 10 MB");
      const bytes = new Uint8Array(await file.arrayBuffer());
      const image = await invoke<TaskImage>("add_task_image", bytes, {
        headers: { "task-id": taskId, "media-type": file.type },
      });
      return image.id;
    },
  };
}

/**
 * Images pasted into the notes of a Task not yet added (batch 5): each waits
 * in the app under a key until Add task writes the Task and its images
 * together, and is drawn from the pasted file meanwhile.
 */
export interface DraftImages {
  source: ImageSource;
  /** Every image staged for this draft, for Add task to send. */
  keys: () => string[];
  /** Lets go of the drawn files of images sent with an added Task. */
  forget: (keys: string[]) => void;
}

export function draftImages(): DraftImages {
  const drawn = new Map<string, string>();
  return {
    source: {
      // An image copied in from a kept Task's notes is read from the core.
      url: (key) => {
        const url = drawn.get(key);
        return url ? Promise.resolve(url) : storedImageUrl(key);
      },
      add: async (file) => {
        if (!IMAGE_TYPES.includes(file.type)) throw new Error("Images must be PNG, JPEG, GIF or WebP, up to 10 MB");
        const bytes = new Uint8Array(await file.arrayBuffer());
        const key = await invoke<string>("stage_task_image", bytes, { headers: { "media-type": file.type } });
        drawn.set(key, URL.createObjectURL(file));
        return key;
      },
    },
    keys: () => [...drawn.keys()],
    forget: (keys) => {
      for (const key of keys) {
        const url = drawn.get(key);
        if (url) URL.revokeObjectURL(url);
        drawn.delete(key);
      }
    },
  };
}
