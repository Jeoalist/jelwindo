// tools/protogen.py tarafından üretildi; elle düzenlemeyin.
// Telif ve lisans bildirimleri kaynak XML'lerdedir (crates/wire/protocols/).

// ---- wayland.xml ----

pub mod wl_display {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_display",
        version: 1,
        requests: &[
            Message { name: "sync", since: 1, args: &[NewId { iface: Some(&super::wl_callback::INTERFACE) }], destructor: false },
            Message { name: "get_registry", since: 1, args: &[NewId { iface: Some(&super::wl_registry::INTERFACE) }], destructor: false },
        ],
        events: &[
            Message { name: "error", since: 1, args: &[Object { nullable: false, iface: None }, Uint, Str { nullable: false }], destructor: false },
            Message { name: "delete_id", since: 1, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const SYNC: u16 = 0;
        pub const GET_REGISTRY: u16 = 1;
    }
    pub mod ev {
        pub const ERROR: u16 = 0;
        pub const DELETE_ID: u16 = 1;
    }
    pub mod error {
        pub const INVALID_OBJECT: u32 = 0;
        pub const INVALID_METHOD: u32 = 1;
        pub const NO_MEMORY: u32 = 2;
        pub const IMPLEMENTATION: u32 = 3;
    }
}
pub mod wl_registry {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_registry",
        version: 1,
        requests: &[
            Message { name: "bind", since: 1, args: &[Uint, NewId { iface: None }], destructor: false },
        ],
        events: &[
            Message { name: "global", since: 1, args: &[Uint, Str { nullable: false }, Uint], destructor: false },
            Message { name: "global_remove", since: 1, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const BIND: u16 = 0;
    }
    pub mod ev {
        pub const GLOBAL: u16 = 0;
        pub const GLOBAL_REMOVE: u16 = 1;
    }
}
pub mod wl_callback {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_callback",
        version: 1,
        requests: &[],
        events: &[
            Message { name: "done", since: 1, args: &[Uint], destructor: true },
        ],
    };
    pub mod ev {
        pub const DONE: u16 = 0;
    }
}
pub mod wl_compositor {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_compositor",
        version: 7,
        requests: &[
            Message { name: "create_surface", since: 1, args: &[NewId { iface: Some(&super::wl_surface::INTERFACE) }], destructor: false },
            Message { name: "create_region", since: 1, args: &[NewId { iface: Some(&super::wl_region::INTERFACE) }], destructor: false },
            Message { name: "release", since: 7, args: &[], destructor: true },
        ],
        events: &[],
    };
    pub mod req {
        pub const CREATE_SURFACE: u16 = 0;
        pub const CREATE_REGION: u16 = 1;
        pub const RELEASE: u16 = 2;
    }
}
pub mod wl_shm_pool {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_shm_pool",
        version: 3,
        requests: &[
            Message { name: "create_buffer", since: 1, args: &[NewId { iface: Some(&super::wl_buffer::INTERFACE) }, Int, Int, Int, Int, Uint], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "resize", since: 1, args: &[Int], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const CREATE_BUFFER: u16 = 0;
        pub const DESTROY: u16 = 1;
        pub const RESIZE: u16 = 2;
    }
    pub mod error {
        pub const INVALID_FORMAT: u32 = 0;
        pub const INVALID_STRIDE: u32 = 1;
    }
}
pub mod wl_shm {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_shm",
        version: 3,
        requests: &[
            Message { name: "create_pool", since: 1, args: &[NewId { iface: Some(&super::wl_shm_pool::INTERFACE) }, Fd, Int], destructor: false },
            Message { name: "release", since: 2, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "format", since: 1, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const CREATE_POOL: u16 = 0;
        pub const RELEASE: u16 = 1;
    }
    pub mod ev {
        pub const FORMAT: u16 = 0;
    }
    pub mod error {
        pub const INVALID_FORMAT: u32 = 0;
        pub const INVALID_STRIDE: u32 = 1;
        pub const INVALID_FD: u32 = 2;
    }
    pub mod format {
        pub const ARGB8888: u32 = 0;
        pub const XRGB8888: u32 = 1;
        pub const C8: u32 = 0x20203843;
        pub const RGB332: u32 = 0x38424752;
        pub const BGR233: u32 = 0x38524742;
        pub const XRGB4444: u32 = 0x32315258;
        pub const XBGR4444: u32 = 0x32314258;
        pub const RGBX4444: u32 = 0x32315852;
        pub const BGRX4444: u32 = 0x32315842;
        pub const ARGB4444: u32 = 0x32315241;
        pub const ABGR4444: u32 = 0x32314241;
        pub const RGBA4444: u32 = 0x32314152;
        pub const BGRA4444: u32 = 0x32314142;
        pub const XRGB1555: u32 = 0x35315258;
        pub const XBGR1555: u32 = 0x35314258;
        pub const RGBX5551: u32 = 0x35315852;
        pub const BGRX5551: u32 = 0x35315842;
        pub const ARGB1555: u32 = 0x35315241;
        pub const ABGR1555: u32 = 0x35314241;
        pub const RGBA5551: u32 = 0x35314152;
        pub const BGRA5551: u32 = 0x35314142;
        pub const RGB565: u32 = 0x36314752;
        pub const BGR565: u32 = 0x36314742;
        pub const RGB888: u32 = 0x34324752;
        pub const BGR888: u32 = 0x34324742;
        pub const XBGR8888: u32 = 0x34324258;
        pub const RGBX8888: u32 = 0x34325852;
        pub const BGRX8888: u32 = 0x34325842;
        pub const ABGR8888: u32 = 0x34324241;
        pub const RGBA8888: u32 = 0x34324152;
        pub const BGRA8888: u32 = 0x34324142;
        pub const XRGB2101010: u32 = 0x30335258;
        pub const XBGR2101010: u32 = 0x30334258;
        pub const RGBX1010102: u32 = 0x30335852;
        pub const BGRX1010102: u32 = 0x30335842;
        pub const ARGB2101010: u32 = 0x30335241;
        pub const ABGR2101010: u32 = 0x30334241;
        pub const RGBA1010102: u32 = 0x30334152;
        pub const BGRA1010102: u32 = 0x30334142;
        pub const YUYV: u32 = 0x56595559;
        pub const YVYU: u32 = 0x55595659;
        pub const UYVY: u32 = 0x59565955;
        pub const VYUY: u32 = 0x59555956;
        pub const AYUV: u32 = 0x56555941;
        pub const NV12: u32 = 0x3231564e;
        pub const NV21: u32 = 0x3132564e;
        pub const NV16: u32 = 0x3631564e;
        pub const NV61: u32 = 0x3136564e;
        pub const YUV410: u32 = 0x39565559;
        pub const YVU410: u32 = 0x39555659;
        pub const YUV411: u32 = 0x31315559;
        pub const YVU411: u32 = 0x31315659;
        pub const YUV420: u32 = 0x32315559;
        pub const YVU420: u32 = 0x32315659;
        pub const YUV422: u32 = 0x36315559;
        pub const YVU422: u32 = 0x36315659;
        pub const YUV444: u32 = 0x34325559;
        pub const YVU444: u32 = 0x34325659;
        pub const R8: u32 = 0x20203852;
        pub const R16: u32 = 0x20363152;
        pub const RG88: u32 = 0x38384752;
        pub const GR88: u32 = 0x38385247;
        pub const RG1616: u32 = 0x32334752;
        pub const GR1616: u32 = 0x32335247;
        pub const XRGB16161616F: u32 = 0x48345258;
        pub const XBGR16161616F: u32 = 0x48344258;
        pub const ARGB16161616F: u32 = 0x48345241;
        pub const ABGR16161616F: u32 = 0x48344241;
        pub const XYUV8888: u32 = 0x56555958;
        pub const VUY888: u32 = 0x34325556;
        pub const VUY101010: u32 = 0x30335556;
        pub const Y210: u32 = 0x30313259;
        pub const Y212: u32 = 0x32313259;
        pub const Y216: u32 = 0x36313259;
        pub const Y410: u32 = 0x30313459;
        pub const Y412: u32 = 0x32313459;
        pub const Y416: u32 = 0x36313459;
        pub const XVYU2101010: u32 = 0x30335658;
        pub const XVYU12_16161616: u32 = 0x36335658;
        pub const XVYU16161616: u32 = 0x38345658;
        pub const Y0L0: u32 = 0x304c3059;
        pub const X0L0: u32 = 0x304c3058;
        pub const Y0L2: u32 = 0x324c3059;
        pub const X0L2: u32 = 0x324c3058;
        pub const YUV420_8BIT: u32 = 0x38305559;
        pub const YUV420_10BIT: u32 = 0x30315559;
        pub const XRGB8888_A8: u32 = 0x38415258;
        pub const XBGR8888_A8: u32 = 0x38414258;
        pub const RGBX8888_A8: u32 = 0x38415852;
        pub const BGRX8888_A8: u32 = 0x38415842;
        pub const RGB888_A8: u32 = 0x38413852;
        pub const BGR888_A8: u32 = 0x38413842;
        pub const RGB565_A8: u32 = 0x38413552;
        pub const BGR565_A8: u32 = 0x38413542;
        pub const NV24: u32 = 0x3432564e;
        pub const NV42: u32 = 0x3234564e;
        pub const P210: u32 = 0x30313250;
        pub const P010: u32 = 0x30313050;
        pub const P012: u32 = 0x32313050;
        pub const P016: u32 = 0x36313050;
        pub const AXBXGXRX106106106106: u32 = 0x30314241;
        pub const NV15: u32 = 0x3531564e;
        pub const Q410: u32 = 0x30313451;
        pub const Q401: u32 = 0x31303451;
        pub const XRGB16161616: u32 = 0x38345258;
        pub const XBGR16161616: u32 = 0x38344258;
        pub const ARGB16161616: u32 = 0x38345241;
        pub const ABGR16161616: u32 = 0x38344241;
        pub const C1: u32 = 0x20203143;
        pub const C2: u32 = 0x20203243;
        pub const C4: u32 = 0x20203443;
        pub const D1: u32 = 0x20203144;
        pub const D2: u32 = 0x20203244;
        pub const D4: u32 = 0x20203444;
        pub const D8: u32 = 0x20203844;
        pub const R1: u32 = 0x20203152;
        pub const R2: u32 = 0x20203252;
        pub const R4: u32 = 0x20203452;
        pub const R10: u32 = 0x20303152;
        pub const R12: u32 = 0x20323152;
        pub const AVUY8888: u32 = 0x59555641;
        pub const XVUY8888: u32 = 0x59555658;
        pub const P030: u32 = 0x30333050;
        pub const RGB161616: u32 = 0x38344752;
        pub const BGR161616: u32 = 0x38344742;
        pub const R16F: u32 = 0x48202052;
        pub const GR1616F: u32 = 0x48205247;
        pub const BGR161616F: u32 = 0x48524742;
        pub const R32F: u32 = 0x46202052;
        pub const GR3232F: u32 = 0x46205247;
        pub const BGR323232F: u32 = 0x46524742;
        pub const ABGR32323232F: u32 = 0x46384241;
        pub const NV20: u32 = 0x3032564e;
        pub const NV30: u32 = 0x3033564e;
        pub const S010: u32 = 0x30313053;
        pub const S210: u32 = 0x30313253;
        pub const S410: u32 = 0x30313453;
        pub const S012: u32 = 0x32313053;
        pub const S212: u32 = 0x32313253;
        pub const S412: u32 = 0x32313453;
        pub const S016: u32 = 0x36313053;
        pub const S216: u32 = 0x36313253;
        pub const S416: u32 = 0x36313453;
        pub const XVUY2101010: u32 = 0x30335958;
        pub const P230: u32 = 0x30333250;
        pub const T430: u32 = 0x30333454;
        pub const Y8: u32 = 0x59455247;
        pub const XYYY2101010: u32 = 0x34415059;
    }
}
pub mod wl_buffer {
    use crate::{Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_buffer",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "release", since: 1, args: &[], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
    }
    pub mod ev {
        pub const RELEASE: u16 = 0;
    }
}
pub mod wl_data_offer {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_data_offer",
        version: 4,
        requests: &[
            Message { name: "accept", since: 1, args: &[Uint, Str { nullable: true }], destructor: false },
            Message { name: "receive", since: 1, args: &[Str { nullable: false }, Fd], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "finish", since: 3, args: &[], destructor: false },
            Message { name: "set_actions", since: 3, args: &[Uint, Uint], destructor: false },
        ],
        events: &[
            Message { name: "offer", since: 1, args: &[Str { nullable: false }], destructor: false },
            Message { name: "source_actions", since: 3, args: &[Uint], destructor: false },
            Message { name: "action", since: 3, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const ACCEPT: u16 = 0;
        pub const RECEIVE: u16 = 1;
        pub const DESTROY: u16 = 2;
        pub const FINISH: u16 = 3;
        pub const SET_ACTIONS: u16 = 4;
    }
    pub mod ev {
        pub const OFFER: u16 = 0;
        pub const SOURCE_ACTIONS: u16 = 1;
        pub const ACTION: u16 = 2;
    }
    pub mod error {
        pub const INVALID_FINISH: u32 = 0;
        pub const INVALID_ACTION_MASK: u32 = 1;
        pub const INVALID_ACTION: u32 = 2;
        pub const INVALID_OFFER: u32 = 3;
    }
}
pub mod wl_data_source {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_data_source",
        version: 4,
        requests: &[
            Message { name: "offer", since: 1, args: &[Str { nullable: false }], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "set_actions", since: 3, args: &[Uint], destructor: false },
        ],
        events: &[
            Message { name: "target", since: 1, args: &[Str { nullable: true }], destructor: false },
            Message { name: "send", since: 1, args: &[Str { nullable: false }, Fd], destructor: false },
            Message { name: "cancelled", since: 1, args: &[], destructor: false },
            Message { name: "dnd_drop_performed", since: 3, args: &[], destructor: false },
            Message { name: "dnd_finished", since: 3, args: &[], destructor: false },
            Message { name: "action", since: 3, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const OFFER: u16 = 0;
        pub const DESTROY: u16 = 1;
        pub const SET_ACTIONS: u16 = 2;
    }
    pub mod ev {
        pub const TARGET: u16 = 0;
        pub const SEND: u16 = 1;
        pub const CANCELLED: u16 = 2;
        pub const DND_DROP_PERFORMED: u16 = 3;
        pub const DND_FINISHED: u16 = 4;
        pub const ACTION: u16 = 5;
    }
    pub mod error {
        pub const INVALID_ACTION_MASK: u32 = 0;
        pub const INVALID_SOURCE: u32 = 1;
    }
}
pub mod wl_data_device {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_data_device",
        version: 4,
        requests: &[
            Message { name: "start_drag", since: 1, args: &[Object { nullable: true, iface: Some(&super::wl_data_source::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }, Object { nullable: true, iface: Some(&super::wl_surface::INTERFACE) }, Uint], destructor: false },
            Message { name: "set_selection", since: 1, args: &[Object { nullable: true, iface: Some(&super::wl_data_source::INTERFACE) }, Uint], destructor: false },
            Message { name: "release", since: 2, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "data_offer", since: 1, args: &[NewId { iface: Some(&super::wl_data_offer::INTERFACE) }], destructor: false },
            Message { name: "enter", since: 1, args: &[Uint, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }, Fixed, Fixed, Object { nullable: true, iface: Some(&super::wl_data_offer::INTERFACE) }], destructor: false },
            Message { name: "leave", since: 1, args: &[], destructor: false },
            Message { name: "motion", since: 1, args: &[Uint, Fixed, Fixed], destructor: false },
            Message { name: "drop", since: 1, args: &[], destructor: false },
            Message { name: "selection", since: 1, args: &[Object { nullable: true, iface: Some(&super::wl_data_offer::INTERFACE) }], destructor: false },
        ],
    };
    pub mod req {
        pub const START_DRAG: u16 = 0;
        pub const SET_SELECTION: u16 = 1;
        pub const RELEASE: u16 = 2;
    }
    pub mod ev {
        pub const DATA_OFFER: u16 = 0;
        pub const ENTER: u16 = 1;
        pub const LEAVE: u16 = 2;
        pub const MOTION: u16 = 3;
        pub const DROP: u16 = 4;
        pub const SELECTION: u16 = 5;
    }
    pub mod error {
        pub const ROLE: u32 = 0;
        pub const USED_SOURCE: u32 = 1;
    }
}
pub mod wl_data_device_manager {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_data_device_manager",
        version: 4,
        requests: &[
            Message { name: "create_data_source", since: 1, args: &[NewId { iface: Some(&super::wl_data_source::INTERFACE) }], destructor: false },
            Message { name: "get_data_device", since: 1, args: &[NewId { iface: Some(&super::wl_data_device::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_seat::INTERFACE) }], destructor: false },
            Message { name: "release", since: 4, args: &[], destructor: true },
        ],
        events: &[],
    };
    pub mod req {
        pub const CREATE_DATA_SOURCE: u16 = 0;
        pub const GET_DATA_DEVICE: u16 = 1;
        pub const RELEASE: u16 = 2;
    }
    pub mod dnd_action {
        pub const NONE: u32 = 0;
        pub const COPY: u32 = 1;
        pub const MOVE: u32 = 2;
        pub const ASK: u32 = 4;
    }
}
pub mod wl_shell {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_shell",
        version: 1,
        requests: &[
            Message { name: "get_shell_surface", since: 1, args: &[NewId { iface: Some(&super::wl_shell_surface::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const GET_SHELL_SURFACE: u16 = 0;
    }
    pub mod error {
        pub const ROLE: u32 = 0;
    }
}
pub mod wl_shell_surface {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_shell_surface",
        version: 1,
        requests: &[
            Message { name: "pong", since: 1, args: &[Uint], destructor: false },
            Message { name: "move", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_seat::INTERFACE) }, Uint], destructor: false },
            Message { name: "resize", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_seat::INTERFACE) }, Uint, Uint], destructor: false },
            Message { name: "set_toplevel", since: 1, args: &[], destructor: false },
            Message { name: "set_transient", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }, Int, Int, Uint], destructor: false },
            Message { name: "set_fullscreen", since: 1, args: &[Uint, Uint, Object { nullable: true, iface: Some(&super::wl_output::INTERFACE) }], destructor: false },
            Message { name: "set_popup", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_seat::INTERFACE) }, Uint, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }, Int, Int, Uint], destructor: false },
            Message { name: "set_maximized", since: 1, args: &[Object { nullable: true, iface: Some(&super::wl_output::INTERFACE) }], destructor: false },
            Message { name: "set_title", since: 1, args: &[Str { nullable: false }], destructor: false },
            Message { name: "set_class", since: 1, args: &[Str { nullable: false }], destructor: false },
        ],
        events: &[
            Message { name: "ping", since: 1, args: &[Uint], destructor: false },
            Message { name: "configure", since: 1, args: &[Uint, Int, Int], destructor: false },
            Message { name: "popup_done", since: 1, args: &[], destructor: false },
        ],
    };
    pub mod req {
        pub const PONG: u16 = 0;
        pub const MOVE: u16 = 1;
        pub const RESIZE: u16 = 2;
        pub const SET_TOPLEVEL: u16 = 3;
        pub const SET_TRANSIENT: u16 = 4;
        pub const SET_FULLSCREEN: u16 = 5;
        pub const SET_POPUP: u16 = 6;
        pub const SET_MAXIMIZED: u16 = 7;
        pub const SET_TITLE: u16 = 8;
        pub const SET_CLASS: u16 = 9;
    }
    pub mod ev {
        pub const PING: u16 = 0;
        pub const CONFIGURE: u16 = 1;
        pub const POPUP_DONE: u16 = 2;
    }
    pub mod resize {
        pub const NONE: u32 = 0;
        pub const TOP: u32 = 1;
        pub const BOTTOM: u32 = 2;
        pub const LEFT: u32 = 4;
        pub const TOP_LEFT: u32 = 5;
        pub const BOTTOM_LEFT: u32 = 6;
        pub const RIGHT: u32 = 8;
        pub const TOP_RIGHT: u32 = 9;
        pub const BOTTOM_RIGHT: u32 = 0xa;
    }
    pub mod transient {
        pub const INACTIVE: u32 = 1;
    }
    pub mod fullscreen_method {
        pub const DEFAULT: u32 = 0;
        pub const SCALE: u32 = 1;
        pub const DRIVER: u32 = 2;
        pub const FILL: u32 = 3;
    }
}
pub mod wl_surface {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_surface",
        version: 7,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "attach", since: 1, args: &[Object { nullable: true, iface: Some(&super::wl_buffer::INTERFACE) }, Int, Int], destructor: false },
            Message { name: "damage", since: 1, args: &[Int, Int, Int, Int], destructor: false },
            Message { name: "frame", since: 1, args: &[NewId { iface: Some(&super::wl_callback::INTERFACE) }], destructor: false },
            Message { name: "set_opaque_region", since: 1, args: &[Object { nullable: true, iface: Some(&super::wl_region::INTERFACE) }], destructor: false },
            Message { name: "set_input_region", since: 1, args: &[Object { nullable: true, iface: Some(&super::wl_region::INTERFACE) }], destructor: false },
            Message { name: "commit", since: 1, args: &[], destructor: false },
            Message { name: "set_buffer_transform", since: 2, args: &[Int], destructor: false },
            Message { name: "set_buffer_scale", since: 3, args: &[Int], destructor: false },
            Message { name: "damage_buffer", since: 4, args: &[Int, Int, Int, Int], destructor: false },
            Message { name: "offset", since: 5, args: &[Int, Int], destructor: false },
            Message { name: "get_release", since: 7, args: &[NewId { iface: Some(&super::wl_callback::INTERFACE) }], destructor: false },
        ],
        events: &[
            Message { name: "enter", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_output::INTERFACE) }], destructor: false },
            Message { name: "leave", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_output::INTERFACE) }], destructor: false },
            Message { name: "preferred_buffer_scale", since: 6, args: &[Int], destructor: false },
            Message { name: "preferred_buffer_transform", since: 6, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const ATTACH: u16 = 1;
        pub const DAMAGE: u16 = 2;
        pub const FRAME: u16 = 3;
        pub const SET_OPAQUE_REGION: u16 = 4;
        pub const SET_INPUT_REGION: u16 = 5;
        pub const COMMIT: u16 = 6;
        pub const SET_BUFFER_TRANSFORM: u16 = 7;
        pub const SET_BUFFER_SCALE: u16 = 8;
        pub const DAMAGE_BUFFER: u16 = 9;
        pub const OFFSET: u16 = 10;
        pub const GET_RELEASE: u16 = 11;
    }
    pub mod ev {
        pub const ENTER: u16 = 0;
        pub const LEAVE: u16 = 1;
        pub const PREFERRED_BUFFER_SCALE: u16 = 2;
        pub const PREFERRED_BUFFER_TRANSFORM: u16 = 3;
    }
    pub mod error {
        pub const INVALID_SCALE: u32 = 0;
        pub const INVALID_TRANSFORM: u32 = 1;
        pub const INVALID_SIZE: u32 = 2;
        pub const INVALID_OFFSET: u32 = 3;
        pub const DEFUNCT_ROLE_OBJECT: u32 = 4;
        pub const NO_BUFFER: u32 = 5;
    }
}
pub mod wl_seat {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_seat",
        version: 11,
        requests: &[
            Message { name: "get_pointer", since: 1, args: &[NewId { iface: Some(&super::wl_pointer::INTERFACE) }], destructor: false },
            Message { name: "get_keyboard", since: 1, args: &[NewId { iface: Some(&super::wl_keyboard::INTERFACE) }], destructor: false },
            Message { name: "get_touch", since: 1, args: &[NewId { iface: Some(&super::wl_touch::INTERFACE) }], destructor: false },
            Message { name: "release", since: 5, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "capabilities", since: 1, args: &[Uint], destructor: false },
            Message { name: "name", since: 2, args: &[Str { nullable: false }], destructor: false },
        ],
    };
    pub mod req {
        pub const GET_POINTER: u16 = 0;
        pub const GET_KEYBOARD: u16 = 1;
        pub const GET_TOUCH: u16 = 2;
        pub const RELEASE: u16 = 3;
    }
    pub mod ev {
        pub const CAPABILITIES: u16 = 0;
        pub const NAME: u16 = 1;
    }
    pub mod capability {
        pub const POINTER: u32 = 1;
        pub const KEYBOARD: u32 = 2;
        pub const TOUCH: u32 = 4;
    }
    pub mod error {
        pub const MISSING_CAPABILITY: u32 = 0;
    }
}
pub mod wl_pointer {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_pointer",
        version: 11,
        requests: &[
            Message { name: "set_cursor", since: 1, args: &[Uint, Object { nullable: true, iface: Some(&super::wl_surface::INTERFACE) }, Int, Int], destructor: false },
            Message { name: "release", since: 3, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "enter", since: 1, args: &[Uint, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }, Fixed, Fixed], destructor: false },
            Message { name: "leave", since: 1, args: &[Uint, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }], destructor: false },
            Message { name: "motion", since: 1, args: &[Uint, Fixed, Fixed], destructor: false },
            Message { name: "button", since: 1, args: &[Uint, Uint, Uint, Uint], destructor: false },
            Message { name: "axis", since: 1, args: &[Uint, Uint, Fixed], destructor: false },
            Message { name: "frame", since: 5, args: &[], destructor: false },
            Message { name: "axis_source", since: 5, args: &[Uint], destructor: false },
            Message { name: "axis_stop", since: 5, args: &[Uint, Uint], destructor: false },
            Message { name: "axis_discrete", since: 5, args: &[Uint, Int], destructor: false },
            Message { name: "axis_value120", since: 8, args: &[Uint, Int], destructor: false },
            Message { name: "axis_relative_direction", since: 9, args: &[Uint, Uint], destructor: false },
            Message { name: "warp", since: 11, args: &[Fixed, Fixed], destructor: false },
        ],
    };
    pub mod req {
        pub const SET_CURSOR: u16 = 0;
        pub const RELEASE: u16 = 1;
    }
    pub mod ev {
        pub const ENTER: u16 = 0;
        pub const LEAVE: u16 = 1;
        pub const MOTION: u16 = 2;
        pub const BUTTON: u16 = 3;
        pub const AXIS: u16 = 4;
        pub const FRAME: u16 = 5;
        pub const AXIS_SOURCE: u16 = 6;
        pub const AXIS_STOP: u16 = 7;
        pub const AXIS_DISCRETE: u16 = 8;
        pub const AXIS_VALUE120: u16 = 9;
        pub const AXIS_RELATIVE_DIRECTION: u16 = 10;
        pub const WARP: u16 = 11;
    }
    pub mod error {
        pub const ROLE: u32 = 0;
    }
    pub mod button_state {
        pub const RELEASED: u32 = 0;
        pub const PRESSED: u32 = 1;
    }
    pub mod axis {
        pub const VERTICAL_SCROLL: u32 = 0;
        pub const HORIZONTAL_SCROLL: u32 = 1;
    }
    pub mod axis_source {
        pub const WHEEL: u32 = 0;
        pub const FINGER: u32 = 1;
        pub const CONTINUOUS: u32 = 2;
        pub const WHEEL_TILT: u32 = 3;
    }
    pub mod axis_relative_direction {
        pub const IDENTICAL: u32 = 0;
        pub const INVERTED: u32 = 1;
    }
}
pub mod wl_keyboard {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_keyboard",
        version: 11,
        requests: &[
            Message { name: "release", since: 3, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "keymap", since: 1, args: &[Uint, Fd, Uint], destructor: false },
            Message { name: "enter", since: 1, args: &[Uint, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }, Array], destructor: false },
            Message { name: "leave", since: 1, args: &[Uint, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }], destructor: false },
            Message { name: "key", since: 1, args: &[Uint, Uint, Uint, Uint], destructor: false },
            Message { name: "modifiers", since: 1, args: &[Uint, Uint, Uint, Uint, Uint], destructor: false },
            Message { name: "repeat_info", since: 4, args: &[Int, Int], destructor: false },
        ],
    };
    pub mod req {
        pub const RELEASE: u16 = 0;
    }
    pub mod ev {
        pub const KEYMAP: u16 = 0;
        pub const ENTER: u16 = 1;
        pub const LEAVE: u16 = 2;
        pub const KEY: u16 = 3;
        pub const MODIFIERS: u16 = 4;
        pub const REPEAT_INFO: u16 = 5;
    }
    pub mod keymap_format {
        pub const NO_KEYMAP: u32 = 0;
        pub const XKB_V1: u32 = 1;
    }
    pub mod key_state {
        pub const RELEASED: u32 = 0;
        pub const PRESSED: u32 = 1;
        pub const REPEATED: u32 = 2;
    }
}
pub mod wl_touch {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_touch",
        version: 11,
        requests: &[
            Message { name: "release", since: 3, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "down", since: 1, args: &[Uint, Uint, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }, Int, Fixed, Fixed], destructor: false },
            Message { name: "up", since: 1, args: &[Uint, Uint, Int], destructor: false },
            Message { name: "motion", since: 1, args: &[Uint, Int, Fixed, Fixed], destructor: false },
            Message { name: "frame", since: 1, args: &[], destructor: false },
            Message { name: "cancel", since: 1, args: &[], destructor: false },
            Message { name: "shape", since: 6, args: &[Int, Fixed, Fixed], destructor: false },
            Message { name: "orientation", since: 6, args: &[Int, Fixed], destructor: false },
        ],
    };
    pub mod req {
        pub const RELEASE: u16 = 0;
    }
    pub mod ev {
        pub const DOWN: u16 = 0;
        pub const UP: u16 = 1;
        pub const MOTION: u16 = 2;
        pub const FRAME: u16 = 3;
        pub const CANCEL: u16 = 4;
        pub const SHAPE: u16 = 5;
        pub const ORIENTATION: u16 = 6;
    }
}
pub mod wl_output {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_output",
        version: 4,
        requests: &[
            Message { name: "release", since: 3, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "geometry", since: 1, args: &[Int, Int, Int, Int, Int, Str { nullable: false }, Str { nullable: false }, Int], destructor: false },
            Message { name: "mode", since: 1, args: &[Uint, Int, Int, Int], destructor: false },
            Message { name: "done", since: 2, args: &[], destructor: false },
            Message { name: "scale", since: 2, args: &[Int], destructor: false },
            Message { name: "name", since: 4, args: &[Str { nullable: false }], destructor: false },
            Message { name: "description", since: 4, args: &[Str { nullable: false }], destructor: false },
        ],
    };
    pub mod req {
        pub const RELEASE: u16 = 0;
    }
    pub mod ev {
        pub const GEOMETRY: u16 = 0;
        pub const MODE: u16 = 1;
        pub const DONE: u16 = 2;
        pub const SCALE: u16 = 3;
        pub const NAME: u16 = 4;
        pub const DESCRIPTION: u16 = 5;
    }
    pub mod subpixel {
        pub const UNKNOWN: u32 = 0;
        pub const NONE: u32 = 1;
        pub const HORIZONTAL_RGB: u32 = 2;
        pub const HORIZONTAL_BGR: u32 = 3;
        pub const VERTICAL_RGB: u32 = 4;
        pub const VERTICAL_BGR: u32 = 5;
    }
    pub mod transform {
        pub const NORMAL: u32 = 0;
        pub const _90: u32 = 1;
        pub const _180: u32 = 2;
        pub const _270: u32 = 3;
        pub const FLIPPED: u32 = 4;
        pub const FLIPPED_90: u32 = 5;
        pub const FLIPPED_180: u32 = 6;
        pub const FLIPPED_270: u32 = 7;
    }
    pub mod mode {
        pub const CURRENT: u32 = 1;
        pub const PREFERRED: u32 = 2;
    }
}
pub mod wl_region {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_region",
        version: 7,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "add", since: 1, args: &[Int, Int, Int, Int], destructor: false },
            Message { name: "subtract", since: 1, args: &[Int, Int, Int, Int], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const ADD: u16 = 1;
        pub const SUBTRACT: u16 = 2;
    }
}
pub mod wl_subcompositor {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_subcompositor",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "get_subsurface", since: 1, args: &[NewId { iface: Some(&super::wl_subsurface::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const GET_SUBSURFACE: u16 = 1;
    }
    pub mod error {
        pub const BAD_SURFACE: u32 = 0;
        pub const BAD_PARENT: u32 = 1;
    }
}
pub mod wl_subsurface {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_subsurface",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "set_position", since: 1, args: &[Int, Int], destructor: false },
            Message { name: "place_above", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }], destructor: false },
            Message { name: "place_below", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }], destructor: false },
            Message { name: "set_sync", since: 1, args: &[], destructor: false },
            Message { name: "set_desync", since: 1, args: &[], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const SET_POSITION: u16 = 1;
        pub const PLACE_ABOVE: u16 = 2;
        pub const PLACE_BELOW: u16 = 3;
        pub const SET_SYNC: u16 = 4;
        pub const SET_DESYNC: u16 = 5;
    }
    pub mod error {
        pub const BAD_SURFACE: u32 = 0;
    }
}
pub mod wl_fixes {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wl_fixes",
        version: 2,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "destroy_registry", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_registry::INTERFACE) }], destructor: false },
            Message { name: "ack_global_remove", since: 2, args: &[Object { nullable: false, iface: Some(&super::wl_registry::INTERFACE) }, Uint], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const DESTROY_REGISTRY: u16 = 1;
        pub const ACK_GLOBAL_REMOVE: u16 = 2;
    }
    pub mod error {
        pub const INVALID_ACK_REMOVE: u32 = 0;
    }
}

// ---- cursor-shape-v1.xml ----

pub mod wp_cursor_shape_manager_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wp_cursor_shape_manager_v1",
        version: 2,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "get_pointer", since: 1, args: &[NewId { iface: Some(&super::wp_cursor_shape_device_v1::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_pointer::INTERFACE) }], destructor: false },
            Message { name: "get_tablet_tool_v2", since: 1, args: &[NewId { iface: Some(&super::wp_cursor_shape_device_v1::INTERFACE) }, Object { nullable: false, iface: Some(&super::zwp_tablet_tool_v2::INTERFACE) }], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const GET_POINTER: u16 = 1;
        pub const GET_TABLET_TOOL_V2: u16 = 2;
    }
}
pub mod wp_cursor_shape_device_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wp_cursor_shape_device_v1",
        version: 2,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "set_shape", since: 1, args: &[Uint, Uint], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const SET_SHAPE: u16 = 1;
    }
    pub mod shape {
        pub const DEFAULT: u32 = 1;
        pub const CONTEXT_MENU: u32 = 2;
        pub const HELP: u32 = 3;
        pub const POINTER: u32 = 4;
        pub const PROGRESS: u32 = 5;
        pub const WAIT: u32 = 6;
        pub const CELL: u32 = 7;
        pub const CROSSHAIR: u32 = 8;
        pub const TEXT: u32 = 9;
        pub const VERTICAL_TEXT: u32 = 0xa;
        pub const ALIAS: u32 = 0xb;
        pub const COPY: u32 = 0xc;
        pub const MOVE: u32 = 0xd;
        pub const NO_DROP: u32 = 0xe;
        pub const NOT_ALLOWED: u32 = 0xf;
        pub const GRAB: u32 = 0x10;
        pub const GRABBING: u32 = 0x11;
        pub const E_RESIZE: u32 = 0x12;
        pub const N_RESIZE: u32 = 0x13;
        pub const NE_RESIZE: u32 = 0x14;
        pub const NW_RESIZE: u32 = 0x15;
        pub const S_RESIZE: u32 = 0x16;
        pub const SE_RESIZE: u32 = 0x17;
        pub const SW_RESIZE: u32 = 0x18;
        pub const W_RESIZE: u32 = 0x19;
        pub const EW_RESIZE: u32 = 0x1a;
        pub const NS_RESIZE: u32 = 0x1b;
        pub const NESW_RESIZE: u32 = 0x1c;
        pub const NWSE_RESIZE: u32 = 0x1d;
        pub const COL_RESIZE: u32 = 0x1e;
        pub const ROW_RESIZE: u32 = 0x1f;
        pub const ALL_SCROLL: u32 = 0x20;
        pub const ZOOM_IN: u32 = 0x21;
        pub const ZOOM_OUT: u32 = 0x22;
        pub const DND_ASK: u32 = 0x23;
        pub const ALL_RESIZE: u32 = 0x24;
    }
    pub mod error {
        pub const INVALID_SHAPE: u32 = 1;
    }
}

// ---- ext-data-control-v1.xml ----

pub mod ext_data_control_manager_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "ext_data_control_manager_v1",
        version: 1,
        requests: &[
            Message { name: "create_data_source", since: 1, args: &[NewId { iface: Some(&super::ext_data_control_source_v1::INTERFACE) }], destructor: false },
            Message { name: "get_data_device", since: 1, args: &[NewId { iface: Some(&super::ext_data_control_device_v1::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_seat::INTERFACE) }], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[],
    };
    pub mod req {
        pub const CREATE_DATA_SOURCE: u16 = 0;
        pub const GET_DATA_DEVICE: u16 = 1;
        pub const DESTROY: u16 = 2;
    }
}
pub mod ext_data_control_device_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "ext_data_control_device_v1",
        version: 1,
        requests: &[
            Message { name: "set_selection", since: 1, args: &[Object { nullable: true, iface: Some(&super::ext_data_control_source_v1::INTERFACE) }], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "set_primary_selection", since: 1, args: &[Object { nullable: true, iface: Some(&super::ext_data_control_source_v1::INTERFACE) }], destructor: false },
        ],
        events: &[
            Message { name: "data_offer", since: 1, args: &[NewId { iface: Some(&super::ext_data_control_offer_v1::INTERFACE) }], destructor: false },
            Message { name: "selection", since: 1, args: &[Object { nullable: true, iface: Some(&super::ext_data_control_offer_v1::INTERFACE) }], destructor: false },
            Message { name: "finished", since: 1, args: &[], destructor: false },
            Message { name: "primary_selection", since: 1, args: &[Object { nullable: true, iface: Some(&super::ext_data_control_offer_v1::INTERFACE) }], destructor: false },
        ],
    };
    pub mod req {
        pub const SET_SELECTION: u16 = 0;
        pub const DESTROY: u16 = 1;
        pub const SET_PRIMARY_SELECTION: u16 = 2;
    }
    pub mod ev {
        pub const DATA_OFFER: u16 = 0;
        pub const SELECTION: u16 = 1;
        pub const FINISHED: u16 = 2;
        pub const PRIMARY_SELECTION: u16 = 3;
    }
    pub mod error {
        pub const USED_SOURCE: u32 = 1;
    }
}
pub mod ext_data_control_source_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "ext_data_control_source_v1",
        version: 1,
        requests: &[
            Message { name: "offer", since: 1, args: &[Str { nullable: false }], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "send", since: 1, args: &[Str { nullable: false }, Fd], destructor: false },
            Message { name: "cancelled", since: 1, args: &[], destructor: false },
        ],
    };
    pub mod req {
        pub const OFFER: u16 = 0;
        pub const DESTROY: u16 = 1;
    }
    pub mod ev {
        pub const SEND: u16 = 0;
        pub const CANCELLED: u16 = 1;
    }
    pub mod error {
        pub const INVALID_OFFER: u32 = 1;
    }
}
pub mod ext_data_control_offer_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "ext_data_control_offer_v1",
        version: 1,
        requests: &[
            Message { name: "receive", since: 1, args: &[Str { nullable: false }, Fd], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "offer", since: 1, args: &[Str { nullable: false }], destructor: false },
        ],
    };
    pub mod req {
        pub const RECEIVE: u16 = 0;
        pub const DESTROY: u16 = 1;
    }
    pub mod ev {
        pub const OFFER: u16 = 0;
    }
}

// ---- ext-idle-notify-v1.xml ----

pub mod ext_idle_notifier_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "ext_idle_notifier_v1",
        version: 2,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "get_idle_notification", since: 1, args: &[NewId { iface: Some(&super::ext_idle_notification_v1::INTERFACE) }, Uint, Object { nullable: false, iface: Some(&super::wl_seat::INTERFACE) }], destructor: false },
            Message { name: "get_input_idle_notification", since: 2, args: &[NewId { iface: Some(&super::ext_idle_notification_v1::INTERFACE) }, Uint, Object { nullable: false, iface: Some(&super::wl_seat::INTERFACE) }], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const GET_IDLE_NOTIFICATION: u16 = 1;
        pub const GET_INPUT_IDLE_NOTIFICATION: u16 = 2;
    }
}
pub mod ext_idle_notification_v1 {
    use crate::{Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "ext_idle_notification_v1",
        version: 2,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "idled", since: 1, args: &[], destructor: false },
            Message { name: "resumed", since: 1, args: &[], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
    }
    pub mod ev {
        pub const IDLED: u16 = 0;
        pub const RESUMED: u16 = 1;
    }
}

// ---- ext-session-lock-v1.xml ----

pub mod ext_session_lock_manager_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "ext_session_lock_manager_v1",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "lock", since: 1, args: &[NewId { iface: Some(&super::ext_session_lock_v1::INTERFACE) }], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const LOCK: u16 = 1;
    }
}
pub mod ext_session_lock_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "ext_session_lock_v1",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "get_lock_surface", since: 1, args: &[NewId { iface: Some(&super::ext_session_lock_surface_v1::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_output::INTERFACE) }], destructor: false },
            Message { name: "unlock_and_destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "locked", since: 1, args: &[], destructor: false },
            Message { name: "finished", since: 1, args: &[], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const GET_LOCK_SURFACE: u16 = 1;
        pub const UNLOCK_AND_DESTROY: u16 = 2;
    }
    pub mod ev {
        pub const LOCKED: u16 = 0;
        pub const FINISHED: u16 = 1;
    }
    pub mod error {
        pub const INVALID_DESTROY: u32 = 0;
        pub const INVALID_UNLOCK: u32 = 1;
        pub const ROLE: u32 = 2;
        pub const DUPLICATE_OUTPUT: u32 = 3;
        pub const ALREADY_CONSTRUCTED: u32 = 4;
    }
}
pub mod ext_session_lock_surface_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "ext_session_lock_surface_v1",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "ack_configure", since: 1, args: &[Uint], destructor: false },
        ],
        events: &[
            Message { name: "configure", since: 1, args: &[Uint, Uint, Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const ACK_CONFIGURE: u16 = 1;
    }
    pub mod ev {
        pub const CONFIGURE: u16 = 0;
    }
    pub mod error {
        pub const COMMIT_BEFORE_FIRST_ACK: u32 = 0;
        pub const NULL_BUFFER: u32 = 1;
        pub const DIMENSIONS_MISMATCH: u32 = 2;
        pub const INVALID_SERIAL: u32 = 3;
    }
}

// ---- fractional-scale-v1.xml ----

pub mod wp_fractional_scale_manager_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wp_fractional_scale_manager_v1",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "get_fractional_scale", since: 1, args: &[NewId { iface: Some(&super::wp_fractional_scale_v1::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const GET_FRACTIONAL_SCALE: u16 = 1;
    }
    pub mod error {
        pub const FRACTIONAL_SCALE_EXISTS: u32 = 0;
    }
}
pub mod wp_fractional_scale_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wp_fractional_scale_v1",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "preferred_scale", since: 1, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
    }
    pub mod ev {
        pub const PREFERRED_SCALE: u16 = 0;
    }
}

// ---- idle-inhibit-unstable-v1.xml ----

pub mod zwp_idle_inhibit_manager_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_idle_inhibit_manager_v1",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "create_inhibitor", since: 1, args: &[NewId { iface: Some(&super::zwp_idle_inhibitor_v1::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const CREATE_INHIBITOR: u16 = 1;
    }
}
pub mod zwp_idle_inhibitor_v1 {
    use crate::{Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_idle_inhibitor_v1",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
    }
}

// ---- keyboard-shortcuts-inhibit-unstable-v1.xml ----

pub mod zwp_keyboard_shortcuts_inhibit_manager_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_keyboard_shortcuts_inhibit_manager_v1",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "inhibit_shortcuts", since: 1, args: &[NewId { iface: Some(&super::zwp_keyboard_shortcuts_inhibitor_v1::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_seat::INTERFACE) }], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const INHIBIT_SHORTCUTS: u16 = 1;
    }
    pub mod error {
        pub const ALREADY_INHIBITED: u32 = 0;
    }
}
pub mod zwp_keyboard_shortcuts_inhibitor_v1 {
    use crate::{Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_keyboard_shortcuts_inhibitor_v1",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "active", since: 1, args: &[], destructor: false },
            Message { name: "inactive", since: 1, args: &[], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
    }
    pub mod ev {
        pub const ACTIVE: u16 = 0;
        pub const INACTIVE: u16 = 1;
    }
}

// ---- linux-dmabuf-v1.xml ----

pub mod zwp_linux_dmabuf_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_linux_dmabuf_v1",
        version: 6,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "create_params", since: 1, args: &[NewId { iface: Some(&super::zwp_linux_buffer_params_v1::INTERFACE) }], destructor: false },
            Message { name: "get_default_feedback", since: 4, args: &[NewId { iface: Some(&super::zwp_linux_dmabuf_feedback_v1::INTERFACE) }], destructor: false },
            Message { name: "get_surface_feedback", since: 4, args: &[NewId { iface: Some(&super::zwp_linux_dmabuf_feedback_v1::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }], destructor: false },
        ],
        events: &[
            Message { name: "format", since: 1, args: &[Uint], destructor: false },
            Message { name: "modifier", since: 3, args: &[Uint, Uint, Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const CREATE_PARAMS: u16 = 1;
        pub const GET_DEFAULT_FEEDBACK: u16 = 2;
        pub const GET_SURFACE_FEEDBACK: u16 = 3;
    }
    pub mod ev {
        pub const FORMAT: u16 = 0;
        pub const MODIFIER: u16 = 1;
    }
}
pub mod zwp_linux_buffer_params_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_linux_buffer_params_v1",
        version: 6,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "add", since: 1, args: &[Fd, Uint, Uint, Uint, Uint, Uint], destructor: false },
            Message { name: "create", since: 1, args: &[Int, Int, Uint, Uint], destructor: false },
            Message { name: "create_immed", since: 2, args: &[NewId { iface: Some(&super::wl_buffer::INTERFACE) }, Int, Int, Uint, Uint], destructor: false },
            Message { name: "set_sampling_device", since: 6, args: &[Array], destructor: false },
        ],
        events: &[
            Message { name: "created", since: 1, args: &[NewId { iface: Some(&super::wl_buffer::INTERFACE) }], destructor: false },
            Message { name: "failed", since: 1, args: &[], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const ADD: u16 = 1;
        pub const CREATE: u16 = 2;
        pub const CREATE_IMMED: u16 = 3;
        pub const SET_SAMPLING_DEVICE: u16 = 4;
    }
    pub mod ev {
        pub const CREATED: u16 = 0;
        pub const FAILED: u16 = 1;
    }
    pub mod error {
        pub const ALREADY_USED: u32 = 0;
        pub const PLANE_IDX: u32 = 1;
        pub const PLANE_SET: u32 = 2;
        pub const INCOMPLETE: u32 = 3;
        pub const INVALID_FORMAT: u32 = 4;
        pub const INVALID_DIMENSIONS: u32 = 5;
        pub const OUT_OF_BOUNDS: u32 = 6;
        pub const INVALID_WL_BUFFER: u32 = 7;
        pub const INVALID_DEV_T_SIZE: u32 = 8;
    }
    pub mod flags {
        pub const Y_INVERT: u32 = 1;
        pub const INTERLACED: u32 = 2;
        pub const BOTTOM_FIRST: u32 = 4;
    }
}
pub mod zwp_linux_dmabuf_feedback_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_linux_dmabuf_feedback_v1",
        version: 6,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "done", since: 1, args: &[], destructor: false },
            Message { name: "format_table", since: 1, args: &[Fd, Uint], destructor: false },
            Message { name: "main_device", since: 1, args: &[Array], destructor: false },
            Message { name: "tranche_done", since: 1, args: &[], destructor: false },
            Message { name: "tranche_target_device", since: 1, args: &[Array], destructor: false },
            Message { name: "tranche_formats", since: 1, args: &[Array], destructor: false },
            Message { name: "tranche_flags", since: 1, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
    }
    pub mod ev {
        pub const DONE: u16 = 0;
        pub const FORMAT_TABLE: u16 = 1;
        pub const MAIN_DEVICE: u16 = 2;
        pub const TRANCHE_DONE: u16 = 3;
        pub const TRANCHE_TARGET_DEVICE: u16 = 4;
        pub const TRANCHE_FORMATS: u16 = 5;
        pub const TRANCHE_FLAGS: u16 = 6;
    }
    pub mod tranche_flags {
        pub const SCANOUT: u32 = 1;
        pub const SAMPLING: u32 = 2;
    }
}

// ---- pointer-constraints-unstable-v1.xml ----

pub mod zwp_pointer_constraints_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_pointer_constraints_v1",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "lock_pointer", since: 1, args: &[NewId { iface: Some(&super::zwp_locked_pointer_v1::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_pointer::INTERFACE) }, Object { nullable: true, iface: Some(&super::wl_region::INTERFACE) }, Uint], destructor: false },
            Message { name: "confine_pointer", since: 1, args: &[NewId { iface: Some(&super::zwp_confined_pointer_v1::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_pointer::INTERFACE) }, Object { nullable: true, iface: Some(&super::wl_region::INTERFACE) }, Uint], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const LOCK_POINTER: u16 = 1;
        pub const CONFINE_POINTER: u16 = 2;
    }
    pub mod error {
        pub const ALREADY_CONSTRAINED: u32 = 1;
    }
    pub mod lifetime {
        pub const ONESHOT: u32 = 1;
        pub const PERSISTENT: u32 = 2;
    }
}
pub mod zwp_locked_pointer_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_locked_pointer_v1",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "set_cursor_position_hint", since: 1, args: &[Fixed, Fixed], destructor: false },
            Message { name: "set_region", since: 1, args: &[Object { nullable: true, iface: Some(&super::wl_region::INTERFACE) }], destructor: false },
        ],
        events: &[
            Message { name: "locked", since: 1, args: &[], destructor: false },
            Message { name: "unlocked", since: 1, args: &[], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const SET_CURSOR_POSITION_HINT: u16 = 1;
        pub const SET_REGION: u16 = 2;
    }
    pub mod ev {
        pub const LOCKED: u16 = 0;
        pub const UNLOCKED: u16 = 1;
    }
}
pub mod zwp_confined_pointer_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_confined_pointer_v1",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "set_region", since: 1, args: &[Object { nullable: true, iface: Some(&super::wl_region::INTERFACE) }], destructor: false },
        ],
        events: &[
            Message { name: "confined", since: 1, args: &[], destructor: false },
            Message { name: "unconfined", since: 1, args: &[], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const SET_REGION: u16 = 1;
    }
    pub mod ev {
        pub const CONFINED: u16 = 0;
        pub const UNCONFINED: u16 = 1;
    }
}

// ---- pointer-gestures-unstable-v1.xml ----

pub mod zwp_pointer_gestures_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_pointer_gestures_v1",
        version: 3,
        requests: &[
            Message { name: "get_swipe_gesture", since: 1, args: &[NewId { iface: Some(&super::zwp_pointer_gesture_swipe_v1::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_pointer::INTERFACE) }], destructor: false },
            Message { name: "get_pinch_gesture", since: 1, args: &[NewId { iface: Some(&super::zwp_pointer_gesture_pinch_v1::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_pointer::INTERFACE) }], destructor: false },
            Message { name: "release", since: 2, args: &[], destructor: true },
            Message { name: "get_hold_gesture", since: 3, args: &[NewId { iface: Some(&super::zwp_pointer_gesture_hold_v1::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_pointer::INTERFACE) }], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const GET_SWIPE_GESTURE: u16 = 0;
        pub const GET_PINCH_GESTURE: u16 = 1;
        pub const RELEASE: u16 = 2;
        pub const GET_HOLD_GESTURE: u16 = 3;
    }
}
pub mod zwp_pointer_gesture_swipe_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_pointer_gesture_swipe_v1",
        version: 3,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "begin", since: 1, args: &[Uint, Uint, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }, Uint], destructor: false },
            Message { name: "update", since: 1, args: &[Uint, Fixed, Fixed], destructor: false },
            Message { name: "end", since: 1, args: &[Uint, Uint, Int], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
    }
    pub mod ev {
        pub const BEGIN: u16 = 0;
        pub const UPDATE: u16 = 1;
        pub const END: u16 = 2;
    }
}
pub mod zwp_pointer_gesture_pinch_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_pointer_gesture_pinch_v1",
        version: 3,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "begin", since: 1, args: &[Uint, Uint, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }, Uint], destructor: false },
            Message { name: "update", since: 1, args: &[Uint, Fixed, Fixed, Fixed, Fixed], destructor: false },
            Message { name: "end", since: 1, args: &[Uint, Uint, Int], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
    }
    pub mod ev {
        pub const BEGIN: u16 = 0;
        pub const UPDATE: u16 = 1;
        pub const END: u16 = 2;
    }
}
pub mod zwp_pointer_gesture_hold_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_pointer_gesture_hold_v1",
        version: 3,
        requests: &[
            Message { name: "destroy", since: 3, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "begin", since: 3, args: &[Uint, Uint, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }, Uint], destructor: false },
            Message { name: "end", since: 3, args: &[Uint, Uint, Int], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
    }
    pub mod ev {
        pub const BEGIN: u16 = 0;
        pub const END: u16 = 1;
    }
}

// ---- presentation-time.xml ----

pub mod wp_presentation {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wp_presentation",
        version: 3,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "feedback", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }, NewId { iface: Some(&super::wp_presentation_feedback::INTERFACE) }], destructor: false },
        ],
        events: &[
            Message { name: "clock_id", since: 1, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const FEEDBACK: u16 = 1;
    }
    pub mod ev {
        pub const CLOCK_ID: u16 = 0;
    }
    pub mod error {
        pub const INVALID_TIMESTAMP: u32 = 0;
        pub const INVALID_FLAG: u32 = 1;
    }
}
pub mod wp_presentation_feedback {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wp_presentation_feedback",
        version: 3,
        requests: &[],
        events: &[
            Message { name: "sync_output", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_output::INTERFACE) }], destructor: false },
            Message { name: "presented", since: 1, args: &[Uint, Uint, Uint, Uint, Uint, Uint, Uint], destructor: true },
            Message { name: "discarded", since: 1, args: &[], destructor: true },
        ],
    };
    pub mod ev {
        pub const SYNC_OUTPUT: u16 = 0;
        pub const PRESENTED: u16 = 1;
        pub const DISCARDED: u16 = 2;
    }
    pub mod kind {
        pub const VSYNC: u32 = 1;
        pub const HW_CLOCK: u32 = 2;
        pub const HW_COMPLETION: u32 = 4;
        pub const ZERO_COPY: u32 = 8;
        pub const FIXED_RATE: u32 = 0x10;
        pub const VARIABLE_RATE: u32 = 0x20;
    }
}

// ---- primary-selection-unstable-v1.xml ----

pub mod zwp_primary_selection_device_manager_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_primary_selection_device_manager_v1",
        version: 1,
        requests: &[
            Message { name: "create_source", since: 1, args: &[NewId { iface: Some(&super::zwp_primary_selection_source_v1::INTERFACE) }], destructor: false },
            Message { name: "get_device", since: 1, args: &[NewId { iface: Some(&super::zwp_primary_selection_device_v1::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_seat::INTERFACE) }], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[],
    };
    pub mod req {
        pub const CREATE_SOURCE: u16 = 0;
        pub const GET_DEVICE: u16 = 1;
        pub const DESTROY: u16 = 2;
    }
}
pub mod zwp_primary_selection_device_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_primary_selection_device_v1",
        version: 1,
        requests: &[
            Message { name: "set_selection", since: 1, args: &[Object { nullable: true, iface: Some(&super::zwp_primary_selection_source_v1::INTERFACE) }, Uint], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "data_offer", since: 1, args: &[NewId { iface: Some(&super::zwp_primary_selection_offer_v1::INTERFACE) }], destructor: false },
            Message { name: "selection", since: 1, args: &[Object { nullable: true, iface: Some(&super::zwp_primary_selection_offer_v1::INTERFACE) }], destructor: false },
        ],
    };
    pub mod req {
        pub const SET_SELECTION: u16 = 0;
        pub const DESTROY: u16 = 1;
    }
    pub mod ev {
        pub const DATA_OFFER: u16 = 0;
        pub const SELECTION: u16 = 1;
    }
}
pub mod zwp_primary_selection_offer_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_primary_selection_offer_v1",
        version: 1,
        requests: &[
            Message { name: "receive", since: 1, args: &[Str { nullable: false }, Fd], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "offer", since: 1, args: &[Str { nullable: false }], destructor: false },
        ],
    };
    pub mod req {
        pub const RECEIVE: u16 = 0;
        pub const DESTROY: u16 = 1;
    }
    pub mod ev {
        pub const OFFER: u16 = 0;
    }
}
pub mod zwp_primary_selection_source_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_primary_selection_source_v1",
        version: 1,
        requests: &[
            Message { name: "offer", since: 1, args: &[Str { nullable: false }], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "send", since: 1, args: &[Str { nullable: false }, Fd], destructor: false },
            Message { name: "cancelled", since: 1, args: &[], destructor: false },
        ],
    };
    pub mod req {
        pub const OFFER: u16 = 0;
        pub const DESTROY: u16 = 1;
    }
    pub mod ev {
        pub const SEND: u16 = 0;
        pub const CANCELLED: u16 = 1;
    }
}

// ---- relative-pointer-unstable-v1.xml ----

pub mod zwp_relative_pointer_manager_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_relative_pointer_manager_v1",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "get_relative_pointer", since: 1, args: &[NewId { iface: Some(&super::zwp_relative_pointer_v1::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_pointer::INTERFACE) }], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const GET_RELATIVE_POINTER: u16 = 1;
    }
}
pub mod zwp_relative_pointer_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_relative_pointer_v1",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "relative_motion", since: 1, args: &[Uint, Uint, Fixed, Fixed, Fixed, Fixed], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
    }
    pub mod ev {
        pub const RELATIVE_MOTION: u16 = 0;
    }
}

// ---- server-decoration.xml ----

pub mod org_kde_kwin_server_decoration_manager {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "org_kde_kwin_server_decoration_manager",
        version: 1,
        requests: &[
            Message { name: "create", since: 1, args: &[NewId { iface: Some(&super::org_kde_kwin_server_decoration::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }], destructor: false },
        ],
        events: &[
            Message { name: "default_mode", since: 1, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const CREATE: u16 = 0;
    }
    pub mod ev {
        pub const DEFAULT_MODE: u16 = 0;
    }
    pub mod mode {
        pub const NONE: u32 = 0;
        pub const CLIENT: u32 = 1;
        pub const SERVER: u32 = 2;
    }
}
pub mod org_kde_kwin_server_decoration {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "org_kde_kwin_server_decoration",
        version: 1,
        requests: &[
            Message { name: "release", since: 1, args: &[], destructor: true },
            Message { name: "request_mode", since: 1, args: &[Uint], destructor: false },
        ],
        events: &[
            Message { name: "mode", since: 1, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const RELEASE: u16 = 0;
        pub const REQUEST_MODE: u16 = 1;
    }
    pub mod ev {
        pub const MODE: u16 = 0;
    }
    pub mod mode {
        pub const NONE: u32 = 0;
        pub const CLIENT: u32 = 1;
        pub const SERVER: u32 = 2;
    }
}

// ---- single-pixel-buffer-v1.xml ----

pub mod wp_single_pixel_buffer_manager_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wp_single_pixel_buffer_manager_v1",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "create_u32_rgba_buffer", since: 1, args: &[NewId { iface: Some(&super::wl_buffer::INTERFACE) }, Uint, Uint, Uint, Uint], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const CREATE_U32_RGBA_BUFFER: u16 = 1;
    }
}

// ---- tablet-v2.xml ----

pub mod zwp_tablet_manager_v2 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_tablet_manager_v2",
        version: 2,
        requests: &[
            Message { name: "get_tablet_seat", since: 1, args: &[NewId { iface: Some(&super::zwp_tablet_seat_v2::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_seat::INTERFACE) }], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[],
    };
    pub mod req {
        pub const GET_TABLET_SEAT: u16 = 0;
        pub const DESTROY: u16 = 1;
    }
}
pub mod zwp_tablet_seat_v2 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_tablet_seat_v2",
        version: 2,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "tablet_added", since: 1, args: &[NewId { iface: Some(&super::zwp_tablet_v2::INTERFACE) }], destructor: false },
            Message { name: "tool_added", since: 1, args: &[NewId { iface: Some(&super::zwp_tablet_tool_v2::INTERFACE) }], destructor: false },
            Message { name: "pad_added", since: 1, args: &[NewId { iface: Some(&super::zwp_tablet_pad_v2::INTERFACE) }], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
    }
    pub mod ev {
        pub const TABLET_ADDED: u16 = 0;
        pub const TOOL_ADDED: u16 = 1;
        pub const PAD_ADDED: u16 = 2;
    }
}
pub mod zwp_tablet_tool_v2 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_tablet_tool_v2",
        version: 2,
        requests: &[
            Message { name: "set_cursor", since: 1, args: &[Uint, Object { nullable: true, iface: Some(&super::wl_surface::INTERFACE) }, Int, Int], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "type", since: 1, args: &[Uint], destructor: false },
            Message { name: "hardware_serial", since: 1, args: &[Uint, Uint], destructor: false },
            Message { name: "hardware_id_wacom", since: 1, args: &[Uint, Uint], destructor: false },
            Message { name: "capability", since: 1, args: &[Uint], destructor: false },
            Message { name: "done", since: 1, args: &[], destructor: false },
            Message { name: "removed", since: 1, args: &[], destructor: false },
            Message { name: "proximity_in", since: 1, args: &[Uint, Object { nullable: false, iface: Some(&super::zwp_tablet_v2::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }], destructor: false },
            Message { name: "proximity_out", since: 1, args: &[], destructor: false },
            Message { name: "down", since: 1, args: &[Uint], destructor: false },
            Message { name: "up", since: 1, args: &[], destructor: false },
            Message { name: "motion", since: 1, args: &[Fixed, Fixed], destructor: false },
            Message { name: "pressure", since: 1, args: &[Uint], destructor: false },
            Message { name: "distance", since: 1, args: &[Uint], destructor: false },
            Message { name: "tilt", since: 1, args: &[Fixed, Fixed], destructor: false },
            Message { name: "rotation", since: 1, args: &[Fixed], destructor: false },
            Message { name: "slider", since: 1, args: &[Int], destructor: false },
            Message { name: "wheel", since: 1, args: &[Fixed, Int], destructor: false },
            Message { name: "button", since: 1, args: &[Uint, Uint, Uint], destructor: false },
            Message { name: "frame", since: 1, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const SET_CURSOR: u16 = 0;
        pub const DESTROY: u16 = 1;
    }
    pub mod ev {
        pub const TYPE: u16 = 0;
        pub const HARDWARE_SERIAL: u16 = 1;
        pub const HARDWARE_ID_WACOM: u16 = 2;
        pub const CAPABILITY: u16 = 3;
        pub const DONE: u16 = 4;
        pub const REMOVED: u16 = 5;
        pub const PROXIMITY_IN: u16 = 6;
        pub const PROXIMITY_OUT: u16 = 7;
        pub const DOWN: u16 = 8;
        pub const UP: u16 = 9;
        pub const MOTION: u16 = 10;
        pub const PRESSURE: u16 = 11;
        pub const DISTANCE: u16 = 12;
        pub const TILT: u16 = 13;
        pub const ROTATION: u16 = 14;
        pub const SLIDER: u16 = 15;
        pub const WHEEL: u16 = 16;
        pub const BUTTON: u16 = 17;
        pub const FRAME: u16 = 18;
    }
    pub mod type_ {
        pub const PEN: u32 = 0x140;
        pub const ERASER: u32 = 0x141;
        pub const BRUSH: u32 = 0x142;
        pub const PENCIL: u32 = 0x143;
        pub const AIRBRUSH: u32 = 0x144;
        pub const FINGER: u32 = 0x145;
        pub const MOUSE: u32 = 0x146;
        pub const LENS: u32 = 0x147;
    }
    pub mod capability {
        pub const TILT: u32 = 1;
        pub const PRESSURE: u32 = 2;
        pub const DISTANCE: u32 = 3;
        pub const ROTATION: u32 = 4;
        pub const SLIDER: u32 = 5;
        pub const WHEEL: u32 = 6;
    }
    pub mod button_state {
        pub const RELEASED: u32 = 0;
        pub const PRESSED: u32 = 1;
    }
    pub mod error {
        pub const ROLE: u32 = 0;
    }
}
pub mod zwp_tablet_v2 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_tablet_v2",
        version: 2,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "name", since: 1, args: &[Str { nullable: false }], destructor: false },
            Message { name: "id", since: 1, args: &[Uint, Uint], destructor: false },
            Message { name: "path", since: 1, args: &[Str { nullable: false }], destructor: false },
            Message { name: "done", since: 1, args: &[], destructor: false },
            Message { name: "removed", since: 1, args: &[], destructor: false },
            Message { name: "bustype", since: 2, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
    }
    pub mod ev {
        pub const NAME: u16 = 0;
        pub const ID: u16 = 1;
        pub const PATH: u16 = 2;
        pub const DONE: u16 = 3;
        pub const REMOVED: u16 = 4;
        pub const BUSTYPE: u16 = 5;
    }
    pub mod bustype {
        pub const USB: u32 = 3;
        pub const BLUETOOTH: u32 = 5;
        pub const VIRTUAL: u32 = 6;
        pub const SERIAL: u32 = 0x11;
        pub const I2C: u32 = 0x18;
    }
}
pub mod zwp_tablet_pad_ring_v2 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_tablet_pad_ring_v2",
        version: 2,
        requests: &[
            Message { name: "set_feedback", since: 1, args: &[Str { nullable: false }, Uint], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "source", since: 1, args: &[Uint], destructor: false },
            Message { name: "angle", since: 1, args: &[Fixed], destructor: false },
            Message { name: "stop", since: 1, args: &[], destructor: false },
            Message { name: "frame", since: 1, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const SET_FEEDBACK: u16 = 0;
        pub const DESTROY: u16 = 1;
    }
    pub mod ev {
        pub const SOURCE: u16 = 0;
        pub const ANGLE: u16 = 1;
        pub const STOP: u16 = 2;
        pub const FRAME: u16 = 3;
    }
    pub mod source {
        pub const FINGER: u32 = 1;
    }
}
pub mod zwp_tablet_pad_strip_v2 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_tablet_pad_strip_v2",
        version: 2,
        requests: &[
            Message { name: "set_feedback", since: 1, args: &[Str { nullable: false }, Uint], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "source", since: 1, args: &[Uint], destructor: false },
            Message { name: "position", since: 1, args: &[Uint], destructor: false },
            Message { name: "stop", since: 1, args: &[], destructor: false },
            Message { name: "frame", since: 1, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const SET_FEEDBACK: u16 = 0;
        pub const DESTROY: u16 = 1;
    }
    pub mod ev {
        pub const SOURCE: u16 = 0;
        pub const POSITION: u16 = 1;
        pub const STOP: u16 = 2;
        pub const FRAME: u16 = 3;
    }
    pub mod source {
        pub const FINGER: u32 = 1;
    }
}
pub mod zwp_tablet_pad_group_v2 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_tablet_pad_group_v2",
        version: 2,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "buttons", since: 1, args: &[Array], destructor: false },
            Message { name: "ring", since: 1, args: &[NewId { iface: Some(&super::zwp_tablet_pad_ring_v2::INTERFACE) }], destructor: false },
            Message { name: "strip", since: 1, args: &[NewId { iface: Some(&super::zwp_tablet_pad_strip_v2::INTERFACE) }], destructor: false },
            Message { name: "modes", since: 1, args: &[Uint], destructor: false },
            Message { name: "done", since: 1, args: &[], destructor: false },
            Message { name: "mode_switch", since: 1, args: &[Uint, Uint, Uint], destructor: false },
            Message { name: "dial", since: 2, args: &[NewId { iface: Some(&super::zwp_tablet_pad_dial_v2::INTERFACE) }], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
    }
    pub mod ev {
        pub const BUTTONS: u16 = 0;
        pub const RING: u16 = 1;
        pub const STRIP: u16 = 2;
        pub const MODES: u16 = 3;
        pub const DONE: u16 = 4;
        pub const MODE_SWITCH: u16 = 5;
        pub const DIAL: u16 = 6;
    }
}
pub mod zwp_tablet_pad_v2 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_tablet_pad_v2",
        version: 2,
        requests: &[
            Message { name: "set_feedback", since: 1, args: &[Uint, Str { nullable: false }, Uint], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "group", since: 1, args: &[NewId { iface: Some(&super::zwp_tablet_pad_group_v2::INTERFACE) }], destructor: false },
            Message { name: "path", since: 1, args: &[Str { nullable: false }], destructor: false },
            Message { name: "buttons", since: 1, args: &[Uint], destructor: false },
            Message { name: "done", since: 1, args: &[], destructor: false },
            Message { name: "button", since: 1, args: &[Uint, Uint, Uint], destructor: false },
            Message { name: "enter", since: 1, args: &[Uint, Object { nullable: false, iface: Some(&super::zwp_tablet_v2::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }], destructor: false },
            Message { name: "leave", since: 1, args: &[Uint, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }], destructor: false },
            Message { name: "removed", since: 1, args: &[], destructor: false },
        ],
    };
    pub mod req {
        pub const SET_FEEDBACK: u16 = 0;
        pub const DESTROY: u16 = 1;
    }
    pub mod ev {
        pub const GROUP: u16 = 0;
        pub const PATH: u16 = 1;
        pub const BUTTONS: u16 = 2;
        pub const DONE: u16 = 3;
        pub const BUTTON: u16 = 4;
        pub const ENTER: u16 = 5;
        pub const LEAVE: u16 = 6;
        pub const REMOVED: u16 = 7;
    }
    pub mod button_state {
        pub const RELEASED: u32 = 0;
        pub const PRESSED: u32 = 1;
    }
}
pub mod zwp_tablet_pad_dial_v2 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwp_tablet_pad_dial_v2",
        version: 2,
        requests: &[
            Message { name: "set_feedback", since: 1, args: &[Str { nullable: false }, Uint], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "delta", since: 1, args: &[Int], destructor: false },
            Message { name: "frame", since: 1, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const SET_FEEDBACK: u16 = 0;
        pub const DESTROY: u16 = 1;
    }
    pub mod ev {
        pub const DELTA: u16 = 0;
        pub const FRAME: u16 = 1;
    }
}

// ---- viewporter.xml ----

pub mod wp_viewporter {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wp_viewporter",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "get_viewport", since: 1, args: &[NewId { iface: Some(&super::wp_viewport::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const GET_VIEWPORT: u16 = 1;
    }
    pub mod error {
        pub const VIEWPORT_EXISTS: u32 = 0;
    }
}
pub mod wp_viewport {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "wp_viewport",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "set_source", since: 1, args: &[Fixed, Fixed, Fixed, Fixed], destructor: false },
            Message { name: "set_destination", since: 1, args: &[Int, Int], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const SET_SOURCE: u16 = 1;
        pub const SET_DESTINATION: u16 = 2;
    }
    pub mod error {
        pub const BAD_VALUE: u32 = 0;
        pub const BAD_SIZE: u32 = 1;
        pub const OUT_OF_BUFFER: u32 = 2;
        pub const NO_SURFACE: u32 = 3;
    }
}

// ---- wlr-data-control-unstable-v1.xml ----

pub mod zwlr_data_control_manager_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwlr_data_control_manager_v1",
        version: 2,
        requests: &[
            Message { name: "create_data_source", since: 1, args: &[NewId { iface: Some(&super::zwlr_data_control_source_v1::INTERFACE) }], destructor: false },
            Message { name: "get_data_device", since: 1, args: &[NewId { iface: Some(&super::zwlr_data_control_device_v1::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_seat::INTERFACE) }], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[],
    };
    pub mod req {
        pub const CREATE_DATA_SOURCE: u16 = 0;
        pub const GET_DATA_DEVICE: u16 = 1;
        pub const DESTROY: u16 = 2;
    }
}
pub mod zwlr_data_control_device_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwlr_data_control_device_v1",
        version: 2,
        requests: &[
            Message { name: "set_selection", since: 1, args: &[Object { nullable: true, iface: Some(&super::zwlr_data_control_source_v1::INTERFACE) }], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "set_primary_selection", since: 2, args: &[Object { nullable: true, iface: Some(&super::zwlr_data_control_source_v1::INTERFACE) }], destructor: false },
        ],
        events: &[
            Message { name: "data_offer", since: 1, args: &[NewId { iface: Some(&super::zwlr_data_control_offer_v1::INTERFACE) }], destructor: false },
            Message { name: "selection", since: 1, args: &[Object { nullable: true, iface: Some(&super::zwlr_data_control_offer_v1::INTERFACE) }], destructor: false },
            Message { name: "finished", since: 1, args: &[], destructor: false },
            Message { name: "primary_selection", since: 2, args: &[Object { nullable: true, iface: Some(&super::zwlr_data_control_offer_v1::INTERFACE) }], destructor: false },
        ],
    };
    pub mod req {
        pub const SET_SELECTION: u16 = 0;
        pub const DESTROY: u16 = 1;
        pub const SET_PRIMARY_SELECTION: u16 = 2;
    }
    pub mod ev {
        pub const DATA_OFFER: u16 = 0;
        pub const SELECTION: u16 = 1;
        pub const FINISHED: u16 = 2;
        pub const PRIMARY_SELECTION: u16 = 3;
    }
    pub mod error {
        pub const USED_SOURCE: u32 = 1;
    }
}
pub mod zwlr_data_control_source_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwlr_data_control_source_v1",
        version: 1,
        requests: &[
            Message { name: "offer", since: 1, args: &[Str { nullable: false }], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "send", since: 1, args: &[Str { nullable: false }, Fd], destructor: false },
            Message { name: "cancelled", since: 1, args: &[], destructor: false },
        ],
    };
    pub mod req {
        pub const OFFER: u16 = 0;
        pub const DESTROY: u16 = 1;
    }
    pub mod ev {
        pub const SEND: u16 = 0;
        pub const CANCELLED: u16 = 1;
    }
    pub mod error {
        pub const INVALID_OFFER: u32 = 1;
    }
}
pub mod zwlr_data_control_offer_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwlr_data_control_offer_v1",
        version: 1,
        requests: &[
            Message { name: "receive", since: 1, args: &[Str { nullable: false }, Fd], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "offer", since: 1, args: &[Str { nullable: false }], destructor: false },
        ],
    };
    pub mod req {
        pub const RECEIVE: u16 = 0;
        pub const DESTROY: u16 = 1;
    }
    pub mod ev {
        pub const OFFER: u16 = 0;
    }
}

// ---- wlr-foreign-toplevel-management-unstable-v1.xml ----

pub mod zwlr_foreign_toplevel_manager_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwlr_foreign_toplevel_manager_v1",
        version: 3,
        requests: &[
            Message { name: "stop", since: 1, args: &[], destructor: false },
        ],
        events: &[
            Message { name: "toplevel", since: 1, args: &[NewId { iface: Some(&super::zwlr_foreign_toplevel_handle_v1::INTERFACE) }], destructor: false },
            Message { name: "finished", since: 1, args: &[], destructor: true },
        ],
    };
    pub mod req {
        pub const STOP: u16 = 0;
    }
    pub mod ev {
        pub const TOPLEVEL: u16 = 0;
        pub const FINISHED: u16 = 1;
    }
}
pub mod zwlr_foreign_toplevel_handle_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwlr_foreign_toplevel_handle_v1",
        version: 3,
        requests: &[
            Message { name: "set_maximized", since: 1, args: &[], destructor: false },
            Message { name: "unset_maximized", since: 1, args: &[], destructor: false },
            Message { name: "set_minimized", since: 1, args: &[], destructor: false },
            Message { name: "unset_minimized", since: 1, args: &[], destructor: false },
            Message { name: "activate", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_seat::INTERFACE) }], destructor: false },
            Message { name: "close", since: 1, args: &[], destructor: false },
            Message { name: "set_rectangle", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }, Int, Int, Int, Int], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "set_fullscreen", since: 2, args: &[Object { nullable: true, iface: Some(&super::wl_output::INTERFACE) }], destructor: false },
            Message { name: "unset_fullscreen", since: 2, args: &[], destructor: false },
        ],
        events: &[
            Message { name: "title", since: 1, args: &[Str { nullable: false }], destructor: false },
            Message { name: "app_id", since: 1, args: &[Str { nullable: false }], destructor: false },
            Message { name: "output_enter", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_output::INTERFACE) }], destructor: false },
            Message { name: "output_leave", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_output::INTERFACE) }], destructor: false },
            Message { name: "state", since: 1, args: &[Array], destructor: false },
            Message { name: "done", since: 1, args: &[], destructor: false },
            Message { name: "closed", since: 1, args: &[], destructor: false },
            Message { name: "parent", since: 3, args: &[Object { nullable: true, iface: Some(&super::zwlr_foreign_toplevel_handle_v1::INTERFACE) }], destructor: false },
        ],
    };
    pub mod req {
        pub const SET_MAXIMIZED: u16 = 0;
        pub const UNSET_MAXIMIZED: u16 = 1;
        pub const SET_MINIMIZED: u16 = 2;
        pub const UNSET_MINIMIZED: u16 = 3;
        pub const ACTIVATE: u16 = 4;
        pub const CLOSE: u16 = 5;
        pub const SET_RECTANGLE: u16 = 6;
        pub const DESTROY: u16 = 7;
        pub const SET_FULLSCREEN: u16 = 8;
        pub const UNSET_FULLSCREEN: u16 = 9;
    }
    pub mod ev {
        pub const TITLE: u16 = 0;
        pub const APP_ID: u16 = 1;
        pub const OUTPUT_ENTER: u16 = 2;
        pub const OUTPUT_LEAVE: u16 = 3;
        pub const STATE: u16 = 4;
        pub const DONE: u16 = 5;
        pub const CLOSED: u16 = 6;
        pub const PARENT: u16 = 7;
    }
    pub mod state {
        pub const MAXIMIZED: u32 = 0;
        pub const MINIMIZED: u32 = 1;
        pub const ACTIVATED: u32 = 2;
        pub const FULLSCREEN: u32 = 3;
    }
    pub mod error {
        pub const INVALID_RECTANGLE: u32 = 0;
    }
}

// ---- wlr-layer-shell-unstable-v1.xml ----

pub mod zwlr_layer_shell_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwlr_layer_shell_v1",
        version: 5,
        requests: &[
            Message { name: "get_layer_surface", since: 1, args: &[NewId { iface: Some(&super::zwlr_layer_surface_v1::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }, Object { nullable: true, iface: Some(&super::wl_output::INTERFACE) }, Uint, Str { nullable: false }], destructor: false },
            Message { name: "destroy", since: 3, args: &[], destructor: true },
        ],
        events: &[],
    };
    pub mod req {
        pub const GET_LAYER_SURFACE: u16 = 0;
        pub const DESTROY: u16 = 1;
    }
    pub mod error {
        pub const ROLE: u32 = 0;
        pub const INVALID_LAYER: u32 = 1;
        pub const ALREADY_CONSTRUCTED: u32 = 2;
    }
    pub mod layer {
        pub const BACKGROUND: u32 = 0;
        pub const BOTTOM: u32 = 1;
        pub const TOP: u32 = 2;
        pub const OVERLAY: u32 = 3;
    }
}
pub mod zwlr_layer_surface_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwlr_layer_surface_v1",
        version: 5,
        requests: &[
            Message { name: "set_size", since: 1, args: &[Uint, Uint], destructor: false },
            Message { name: "set_anchor", since: 1, args: &[Uint], destructor: false },
            Message { name: "set_exclusive_zone", since: 1, args: &[Int], destructor: false },
            Message { name: "set_margin", since: 1, args: &[Int, Int, Int, Int], destructor: false },
            Message { name: "set_keyboard_interactivity", since: 1, args: &[Uint], destructor: false },
            Message { name: "get_popup", since: 1, args: &[Object { nullable: false, iface: Some(&super::xdg_popup::INTERFACE) }], destructor: false },
            Message { name: "ack_configure", since: 1, args: &[Uint], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "set_layer", since: 2, args: &[Uint], destructor: false },
            Message { name: "set_exclusive_edge", since: 5, args: &[Uint], destructor: false },
        ],
        events: &[
            Message { name: "configure", since: 1, args: &[Uint, Uint, Uint], destructor: false },
            Message { name: "closed", since: 1, args: &[], destructor: false },
        ],
    };
    pub mod req {
        pub const SET_SIZE: u16 = 0;
        pub const SET_ANCHOR: u16 = 1;
        pub const SET_EXCLUSIVE_ZONE: u16 = 2;
        pub const SET_MARGIN: u16 = 3;
        pub const SET_KEYBOARD_INTERACTIVITY: u16 = 4;
        pub const GET_POPUP: u16 = 5;
        pub const ACK_CONFIGURE: u16 = 6;
        pub const DESTROY: u16 = 7;
        pub const SET_LAYER: u16 = 8;
        pub const SET_EXCLUSIVE_EDGE: u16 = 9;
    }
    pub mod ev {
        pub const CONFIGURE: u16 = 0;
        pub const CLOSED: u16 = 1;
    }
    pub mod keyboard_interactivity {
        pub const NONE: u32 = 0;
        pub const EXCLUSIVE: u32 = 1;
        pub const ON_DEMAND: u32 = 2;
    }
    pub mod error {
        pub const INVALID_SURFACE_STATE: u32 = 0;
        pub const INVALID_SIZE: u32 = 1;
        pub const INVALID_ANCHOR: u32 = 2;
        pub const INVALID_KEYBOARD_INTERACTIVITY: u32 = 3;
        pub const INVALID_EXCLUSIVE_EDGE: u32 = 4;
    }
    pub mod anchor {
        pub const TOP: u32 = 1;
        pub const BOTTOM: u32 = 2;
        pub const LEFT: u32 = 4;
        pub const RIGHT: u32 = 8;
    }
}

// ---- wlr-screencopy-unstable-v1.xml ----

pub mod zwlr_screencopy_manager_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwlr_screencopy_manager_v1",
        version: 3,
        requests: &[
            Message { name: "capture_output", since: 1, args: &[NewId { iface: Some(&super::zwlr_screencopy_frame_v1::INTERFACE) }, Int, Object { nullable: false, iface: Some(&super::wl_output::INTERFACE) }], destructor: false },
            Message { name: "capture_output_region", since: 1, args: &[NewId { iface: Some(&super::zwlr_screencopy_frame_v1::INTERFACE) }, Int, Object { nullable: false, iface: Some(&super::wl_output::INTERFACE) }, Int, Int, Int, Int], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[],
    };
    pub mod req {
        pub const CAPTURE_OUTPUT: u16 = 0;
        pub const CAPTURE_OUTPUT_REGION: u16 = 1;
        pub const DESTROY: u16 = 2;
    }
}
pub mod zwlr_screencopy_frame_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zwlr_screencopy_frame_v1",
        version: 3,
        requests: &[
            Message { name: "copy", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_buffer::INTERFACE) }], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "copy_with_damage", since: 2, args: &[Object { nullable: false, iface: Some(&super::wl_buffer::INTERFACE) }], destructor: false },
        ],
        events: &[
            Message { name: "buffer", since: 1, args: &[Uint, Uint, Uint, Uint], destructor: false },
            Message { name: "flags", since: 1, args: &[Uint], destructor: false },
            Message { name: "ready", since: 1, args: &[Uint, Uint, Uint], destructor: false },
            Message { name: "failed", since: 1, args: &[], destructor: false },
            Message { name: "damage", since: 2, args: &[Uint, Uint, Uint, Uint], destructor: false },
            Message { name: "linux_dmabuf", since: 3, args: &[Uint, Uint, Uint], destructor: false },
            Message { name: "buffer_done", since: 3, args: &[], destructor: false },
        ],
    };
    pub mod req {
        pub const COPY: u16 = 0;
        pub const DESTROY: u16 = 1;
        pub const COPY_WITH_DAMAGE: u16 = 2;
    }
    pub mod ev {
        pub const BUFFER: u16 = 0;
        pub const FLAGS: u16 = 1;
        pub const READY: u16 = 2;
        pub const FAILED: u16 = 3;
        pub const DAMAGE: u16 = 4;
        pub const LINUX_DMABUF: u16 = 5;
        pub const BUFFER_DONE: u16 = 6;
    }
    pub mod error {
        pub const ALREADY_USED: u32 = 0;
        pub const INVALID_BUFFER: u32 = 1;
    }
    pub mod flags {
        pub const Y_INVERT: u32 = 1;
    }
}

// ---- xdg-activation-v1.xml ----

pub mod xdg_activation_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "xdg_activation_v1",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "get_activation_token", since: 1, args: &[NewId { iface: Some(&super::xdg_activation_token_v1::INTERFACE) }], destructor: false },
            Message { name: "activate", since: 1, args: &[Str { nullable: false }, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const GET_ACTIVATION_TOKEN: u16 = 1;
        pub const ACTIVATE: u16 = 2;
    }
}
pub mod xdg_activation_token_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "xdg_activation_token_v1",
        version: 1,
        requests: &[
            Message { name: "set_serial", since: 1, args: &[Uint, Object { nullable: false, iface: Some(&super::wl_seat::INTERFACE) }], destructor: false },
            Message { name: "set_app_id", since: 1, args: &[Str { nullable: false }], destructor: false },
            Message { name: "set_surface", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }], destructor: false },
            Message { name: "commit", since: 1, args: &[], destructor: false },
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "done", since: 1, args: &[Str { nullable: false }], destructor: false },
        ],
    };
    pub mod req {
        pub const SET_SERIAL: u16 = 0;
        pub const SET_APP_ID: u16 = 1;
        pub const SET_SURFACE: u16 = 2;
        pub const COMMIT: u16 = 3;
        pub const DESTROY: u16 = 4;
    }
    pub mod ev {
        pub const DONE: u16 = 0;
    }
    pub mod error {
        pub const ALREADY_USED: u32 = 0;
    }
}

// ---- xdg-decoration-unstable-v1.xml ----

pub mod zxdg_decoration_manager_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zxdg_decoration_manager_v1",
        version: 2,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "get_toplevel_decoration", since: 1, args: &[NewId { iface: Some(&super::zxdg_toplevel_decoration_v1::INTERFACE) }, Object { nullable: false, iface: Some(&super::xdg_toplevel::INTERFACE) }], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const GET_TOPLEVEL_DECORATION: u16 = 1;
    }
}
pub mod zxdg_toplevel_decoration_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zxdg_toplevel_decoration_v1",
        version: 2,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "set_mode", since: 1, args: &[Uint], destructor: false },
            Message { name: "unset_mode", since: 1, args: &[], destructor: false },
        ],
        events: &[
            Message { name: "configure", since: 1, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const SET_MODE: u16 = 1;
        pub const UNSET_MODE: u16 = 2;
    }
    pub mod ev {
        pub const CONFIGURE: u16 = 0;
    }
    pub mod error {
        pub const UNCONFIGURED_BUFFER: u32 = 0;
        pub const ALREADY_CONSTRUCTED: u32 = 1;
        pub const ORPHANED: u32 = 2;
        pub const INVALID_MODE: u32 = 3;
    }
    pub mod mode {
        pub const CLIENT_SIDE: u32 = 1;
        pub const SERVER_SIDE: u32 = 2;
    }
}

// ---- xdg-output-unstable-v1.xml ----

pub mod zxdg_output_manager_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zxdg_output_manager_v1",
        version: 3,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "get_xdg_output", since: 1, args: &[NewId { iface: Some(&super::zxdg_output_v1::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_output::INTERFACE) }], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const GET_XDG_OUTPUT: u16 = 1;
    }
}
pub mod zxdg_output_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "zxdg_output_v1",
        version: 3,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
        ],
        events: &[
            Message { name: "logical_position", since: 1, args: &[Int, Int], destructor: false },
            Message { name: "logical_size", since: 1, args: &[Int, Int], destructor: false },
            Message { name: "done", since: 1, args: &[], destructor: false },
            Message { name: "name", since: 2, args: &[Str { nullable: false }], destructor: false },
            Message { name: "description", since: 2, args: &[Str { nullable: false }], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
    }
    pub mod ev {
        pub const LOGICAL_POSITION: u16 = 0;
        pub const LOGICAL_SIZE: u16 = 1;
        pub const DONE: u16 = 2;
        pub const NAME: u16 = 3;
        pub const DESCRIPTION: u16 = 4;
    }
}

// ---- xdg-shell.xml ----

pub mod xdg_wm_base {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "xdg_wm_base",
        version: 7,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "create_positioner", since: 1, args: &[NewId { iface: Some(&super::xdg_positioner::INTERFACE) }], destructor: false },
            Message { name: "get_xdg_surface", since: 1, args: &[NewId { iface: Some(&super::xdg_surface::INTERFACE) }, Object { nullable: false, iface: Some(&super::wl_surface::INTERFACE) }], destructor: false },
            Message { name: "pong", since: 1, args: &[Uint], destructor: false },
        ],
        events: &[
            Message { name: "ping", since: 1, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const CREATE_POSITIONER: u16 = 1;
        pub const GET_XDG_SURFACE: u16 = 2;
        pub const PONG: u16 = 3;
    }
    pub mod ev {
        pub const PING: u16 = 0;
    }
    pub mod error {
        pub const ROLE: u32 = 0;
        pub const DEFUNCT_SURFACES: u32 = 1;
        pub const NOT_THE_TOPMOST_POPUP: u32 = 2;
        pub const INVALID_POPUP_PARENT: u32 = 3;
        pub const INVALID_SURFACE_STATE: u32 = 4;
        pub const INVALID_POSITIONER: u32 = 5;
        pub const UNRESPONSIVE: u32 = 6;
    }
}
pub mod xdg_positioner {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "xdg_positioner",
        version: 7,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "set_size", since: 1, args: &[Int, Int], destructor: false },
            Message { name: "set_anchor_rect", since: 1, args: &[Int, Int, Int, Int], destructor: false },
            Message { name: "set_anchor", since: 1, args: &[Uint], destructor: false },
            Message { name: "set_gravity", since: 1, args: &[Uint], destructor: false },
            Message { name: "set_constraint_adjustment", since: 1, args: &[Uint], destructor: false },
            Message { name: "set_offset", since: 1, args: &[Int, Int], destructor: false },
            Message { name: "set_reactive", since: 3, args: &[], destructor: false },
            Message { name: "set_parent_size", since: 3, args: &[Int, Int], destructor: false },
            Message { name: "set_parent_configure", since: 3, args: &[Uint], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const SET_SIZE: u16 = 1;
        pub const SET_ANCHOR_RECT: u16 = 2;
        pub const SET_ANCHOR: u16 = 3;
        pub const SET_GRAVITY: u16 = 4;
        pub const SET_CONSTRAINT_ADJUSTMENT: u16 = 5;
        pub const SET_OFFSET: u16 = 6;
        pub const SET_REACTIVE: u16 = 7;
        pub const SET_PARENT_SIZE: u16 = 8;
        pub const SET_PARENT_CONFIGURE: u16 = 9;
    }
    pub mod error {
        pub const INVALID_INPUT: u32 = 0;
    }
    pub mod anchor {
        pub const NONE: u32 = 0;
        pub const TOP: u32 = 1;
        pub const BOTTOM: u32 = 2;
        pub const LEFT: u32 = 3;
        pub const RIGHT: u32 = 4;
        pub const TOP_LEFT: u32 = 5;
        pub const BOTTOM_LEFT: u32 = 6;
        pub const TOP_RIGHT: u32 = 7;
        pub const BOTTOM_RIGHT: u32 = 8;
    }
    pub mod gravity {
        pub const NONE: u32 = 0;
        pub const TOP: u32 = 1;
        pub const BOTTOM: u32 = 2;
        pub const LEFT: u32 = 3;
        pub const RIGHT: u32 = 4;
        pub const TOP_LEFT: u32 = 5;
        pub const BOTTOM_LEFT: u32 = 6;
        pub const TOP_RIGHT: u32 = 7;
        pub const BOTTOM_RIGHT: u32 = 8;
    }
    pub mod constraint_adjustment {
        pub const NONE: u32 = 0;
        pub const SLIDE_X: u32 = 1;
        pub const SLIDE_Y: u32 = 2;
        pub const FLIP_X: u32 = 4;
        pub const FLIP_Y: u32 = 8;
        pub const RESIZE_X: u32 = 0x10;
        pub const RESIZE_Y: u32 = 0x20;
    }
}
pub mod xdg_surface {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "xdg_surface",
        version: 7,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "get_toplevel", since: 1, args: &[NewId { iface: Some(&super::xdg_toplevel::INTERFACE) }], destructor: false },
            Message { name: "get_popup", since: 1, args: &[NewId { iface: Some(&super::xdg_popup::INTERFACE) }, Object { nullable: true, iface: Some(&super::xdg_surface::INTERFACE) }, Object { nullable: false, iface: Some(&super::xdg_positioner::INTERFACE) }], destructor: false },
            Message { name: "set_window_geometry", since: 1, args: &[Int, Int, Int, Int], destructor: false },
            Message { name: "ack_configure", since: 1, args: &[Uint], destructor: false },
        ],
        events: &[
            Message { name: "configure", since: 1, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const GET_TOPLEVEL: u16 = 1;
        pub const GET_POPUP: u16 = 2;
        pub const SET_WINDOW_GEOMETRY: u16 = 3;
        pub const ACK_CONFIGURE: u16 = 4;
    }
    pub mod ev {
        pub const CONFIGURE: u16 = 0;
    }
    pub mod error {
        pub const NOT_CONSTRUCTED: u32 = 1;
        pub const ALREADY_CONSTRUCTED: u32 = 2;
        pub const UNCONFIGURED_BUFFER: u32 = 3;
        pub const INVALID_SERIAL: u32 = 4;
        pub const INVALID_SIZE: u32 = 5;
        pub const DEFUNCT_ROLE_OBJECT: u32 = 6;
    }
}
pub mod xdg_toplevel {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "xdg_toplevel",
        version: 7,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "set_parent", since: 1, args: &[Object { nullable: true, iface: Some(&super::xdg_toplevel::INTERFACE) }], destructor: false },
            Message { name: "set_title", since: 1, args: &[Str { nullable: false }], destructor: false },
            Message { name: "set_app_id", since: 1, args: &[Str { nullable: false }], destructor: false },
            Message { name: "show_window_menu", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_seat::INTERFACE) }, Uint, Int, Int], destructor: false },
            Message { name: "move", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_seat::INTERFACE) }, Uint], destructor: false },
            Message { name: "resize", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_seat::INTERFACE) }, Uint, Uint], destructor: false },
            Message { name: "set_max_size", since: 1, args: &[Int, Int], destructor: false },
            Message { name: "set_min_size", since: 1, args: &[Int, Int], destructor: false },
            Message { name: "set_maximized", since: 1, args: &[], destructor: false },
            Message { name: "unset_maximized", since: 1, args: &[], destructor: false },
            Message { name: "set_fullscreen", since: 1, args: &[Object { nullable: true, iface: Some(&super::wl_output::INTERFACE) }], destructor: false },
            Message { name: "unset_fullscreen", since: 1, args: &[], destructor: false },
            Message { name: "set_minimized", since: 1, args: &[], destructor: false },
        ],
        events: &[
            Message { name: "configure", since: 1, args: &[Int, Int, Array], destructor: false },
            Message { name: "close", since: 1, args: &[], destructor: false },
            Message { name: "configure_bounds", since: 4, args: &[Int, Int], destructor: false },
            Message { name: "wm_capabilities", since: 5, args: &[Array], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const SET_PARENT: u16 = 1;
        pub const SET_TITLE: u16 = 2;
        pub const SET_APP_ID: u16 = 3;
        pub const SHOW_WINDOW_MENU: u16 = 4;
        pub const MOVE: u16 = 5;
        pub const RESIZE: u16 = 6;
        pub const SET_MAX_SIZE: u16 = 7;
        pub const SET_MIN_SIZE: u16 = 8;
        pub const SET_MAXIMIZED: u16 = 9;
        pub const UNSET_MAXIMIZED: u16 = 10;
        pub const SET_FULLSCREEN: u16 = 11;
        pub const UNSET_FULLSCREEN: u16 = 12;
        pub const SET_MINIMIZED: u16 = 13;
    }
    pub mod ev {
        pub const CONFIGURE: u16 = 0;
        pub const CLOSE: u16 = 1;
        pub const CONFIGURE_BOUNDS: u16 = 2;
        pub const WM_CAPABILITIES: u16 = 3;
    }
    pub mod error {
        pub const INVALID_RESIZE_EDGE: u32 = 0;
        pub const INVALID_PARENT: u32 = 1;
        pub const INVALID_SIZE: u32 = 2;
    }
    pub mod resize_edge {
        pub const NONE: u32 = 0;
        pub const TOP: u32 = 1;
        pub const BOTTOM: u32 = 2;
        pub const LEFT: u32 = 4;
        pub const TOP_LEFT: u32 = 5;
        pub const BOTTOM_LEFT: u32 = 6;
        pub const RIGHT: u32 = 8;
        pub const TOP_RIGHT: u32 = 9;
        pub const BOTTOM_RIGHT: u32 = 0xa;
    }
    pub mod state {
        pub const MAXIMIZED: u32 = 1;
        pub const FULLSCREEN: u32 = 2;
        pub const RESIZING: u32 = 3;
        pub const ACTIVATED: u32 = 4;
        pub const TILED_LEFT: u32 = 5;
        pub const TILED_RIGHT: u32 = 6;
        pub const TILED_TOP: u32 = 7;
        pub const TILED_BOTTOM: u32 = 8;
        pub const SUSPENDED: u32 = 9;
        pub const CONSTRAINED_LEFT: u32 = 0xa;
        pub const CONSTRAINED_RIGHT: u32 = 0xb;
        pub const CONSTRAINED_TOP: u32 = 0xc;
        pub const CONSTRAINED_BOTTOM: u32 = 0xd;
    }
    pub mod wm_capabilities {
        pub const WINDOW_MENU: u32 = 1;
        pub const MAXIMIZE: u32 = 2;
        pub const FULLSCREEN: u32 = 3;
        pub const MINIMIZE: u32 = 4;
    }
}
pub mod xdg_popup {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "xdg_popup",
        version: 7,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "grab", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_seat::INTERFACE) }, Uint], destructor: false },
            Message { name: "reposition", since: 3, args: &[Object { nullable: false, iface: Some(&super::xdg_positioner::INTERFACE) }, Uint], destructor: false },
        ],
        events: &[
            Message { name: "configure", since: 1, args: &[Int, Int, Int, Int], destructor: false },
            Message { name: "popup_done", since: 1, args: &[], destructor: false },
            Message { name: "repositioned", since: 3, args: &[Uint], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const GRAB: u16 = 1;
        pub const REPOSITION: u16 = 2;
    }
    pub mod ev {
        pub const CONFIGURE: u16 = 0;
        pub const POPUP_DONE: u16 = 1;
        pub const REPOSITIONED: u16 = 2;
    }
    pub mod error {
        pub const INVALID_GRAB: u32 = 0;
    }
}

// ---- xdg-toplevel-icon-v1.xml ----

pub mod xdg_toplevel_icon_manager_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "xdg_toplevel_icon_manager_v1",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "create_icon", since: 1, args: &[NewId { iface: Some(&super::xdg_toplevel_icon_v1::INTERFACE) }], destructor: false },
            Message { name: "set_icon", since: 1, args: &[Object { nullable: false, iface: Some(&super::xdg_toplevel::INTERFACE) }, Object { nullable: true, iface: Some(&super::xdg_toplevel_icon_v1::INTERFACE) }], destructor: false },
        ],
        events: &[
            Message { name: "icon_size", since: 1, args: &[Int], destructor: false },
            Message { name: "done", since: 1, args: &[], destructor: false },
        ],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const CREATE_ICON: u16 = 1;
        pub const SET_ICON: u16 = 2;
    }
    pub mod ev {
        pub const ICON_SIZE: u16 = 0;
        pub const DONE: u16 = 1;
    }
}
pub mod xdg_toplevel_icon_v1 {
    use crate::{ArgKind::*, Interface, Message};
    pub static INTERFACE: Interface = Interface {
        name: "xdg_toplevel_icon_v1",
        version: 1,
        requests: &[
            Message { name: "destroy", since: 1, args: &[], destructor: true },
            Message { name: "set_name", since: 1, args: &[Str { nullable: false }], destructor: false },
            Message { name: "add_buffer", since: 1, args: &[Object { nullable: false, iface: Some(&super::wl_buffer::INTERFACE) }, Int], destructor: false },
        ],
        events: &[],
    };
    pub mod req {
        pub const DESTROY: u16 = 0;
        pub const SET_NAME: u16 = 1;
        pub const ADD_BUFFER: u16 = 2;
    }
    pub mod error {
        pub const INVALID_BUFFER: u32 = 1;
        pub const IMMUTABLE: u32 = 2;
        pub const NO_BUFFER: u32 = 3;
    }
}

/// Bilinen tüm arayüzler.
pub static ALL: &[&crate::Interface] = &[
    &wl_display::INTERFACE,
    &wl_registry::INTERFACE,
    &wl_callback::INTERFACE,
    &wl_compositor::INTERFACE,
    &wl_shm_pool::INTERFACE,
    &wl_shm::INTERFACE,
    &wl_buffer::INTERFACE,
    &wl_data_offer::INTERFACE,
    &wl_data_source::INTERFACE,
    &wl_data_device::INTERFACE,
    &wl_data_device_manager::INTERFACE,
    &wl_shell::INTERFACE,
    &wl_shell_surface::INTERFACE,
    &wl_surface::INTERFACE,
    &wl_seat::INTERFACE,
    &wl_pointer::INTERFACE,
    &wl_keyboard::INTERFACE,
    &wl_touch::INTERFACE,
    &wl_output::INTERFACE,
    &wl_region::INTERFACE,
    &wl_subcompositor::INTERFACE,
    &wl_subsurface::INTERFACE,
    &wl_fixes::INTERFACE,
    &wp_cursor_shape_manager_v1::INTERFACE,
    &wp_cursor_shape_device_v1::INTERFACE,
    &ext_data_control_manager_v1::INTERFACE,
    &ext_data_control_device_v1::INTERFACE,
    &ext_data_control_source_v1::INTERFACE,
    &ext_data_control_offer_v1::INTERFACE,
    &ext_idle_notifier_v1::INTERFACE,
    &ext_idle_notification_v1::INTERFACE,
    &ext_session_lock_manager_v1::INTERFACE,
    &ext_session_lock_v1::INTERFACE,
    &ext_session_lock_surface_v1::INTERFACE,
    &wp_fractional_scale_manager_v1::INTERFACE,
    &wp_fractional_scale_v1::INTERFACE,
    &zwp_idle_inhibit_manager_v1::INTERFACE,
    &zwp_idle_inhibitor_v1::INTERFACE,
    &zwp_keyboard_shortcuts_inhibit_manager_v1::INTERFACE,
    &zwp_keyboard_shortcuts_inhibitor_v1::INTERFACE,
    &zwp_linux_dmabuf_v1::INTERFACE,
    &zwp_linux_buffer_params_v1::INTERFACE,
    &zwp_linux_dmabuf_feedback_v1::INTERFACE,
    &zwp_pointer_constraints_v1::INTERFACE,
    &zwp_locked_pointer_v1::INTERFACE,
    &zwp_confined_pointer_v1::INTERFACE,
    &zwp_pointer_gestures_v1::INTERFACE,
    &zwp_pointer_gesture_swipe_v1::INTERFACE,
    &zwp_pointer_gesture_pinch_v1::INTERFACE,
    &zwp_pointer_gesture_hold_v1::INTERFACE,
    &wp_presentation::INTERFACE,
    &wp_presentation_feedback::INTERFACE,
    &zwp_primary_selection_device_manager_v1::INTERFACE,
    &zwp_primary_selection_device_v1::INTERFACE,
    &zwp_primary_selection_offer_v1::INTERFACE,
    &zwp_primary_selection_source_v1::INTERFACE,
    &zwp_relative_pointer_manager_v1::INTERFACE,
    &zwp_relative_pointer_v1::INTERFACE,
    &org_kde_kwin_server_decoration_manager::INTERFACE,
    &org_kde_kwin_server_decoration::INTERFACE,
    &wp_single_pixel_buffer_manager_v1::INTERFACE,
    &zwp_tablet_manager_v2::INTERFACE,
    &zwp_tablet_seat_v2::INTERFACE,
    &zwp_tablet_tool_v2::INTERFACE,
    &zwp_tablet_v2::INTERFACE,
    &zwp_tablet_pad_ring_v2::INTERFACE,
    &zwp_tablet_pad_strip_v2::INTERFACE,
    &zwp_tablet_pad_group_v2::INTERFACE,
    &zwp_tablet_pad_v2::INTERFACE,
    &zwp_tablet_pad_dial_v2::INTERFACE,
    &wp_viewporter::INTERFACE,
    &wp_viewport::INTERFACE,
    &zwlr_data_control_manager_v1::INTERFACE,
    &zwlr_data_control_device_v1::INTERFACE,
    &zwlr_data_control_source_v1::INTERFACE,
    &zwlr_data_control_offer_v1::INTERFACE,
    &zwlr_foreign_toplevel_manager_v1::INTERFACE,
    &zwlr_foreign_toplevel_handle_v1::INTERFACE,
    &zwlr_layer_shell_v1::INTERFACE,
    &zwlr_layer_surface_v1::INTERFACE,
    &zwlr_screencopy_manager_v1::INTERFACE,
    &zwlr_screencopy_frame_v1::INTERFACE,
    &xdg_activation_v1::INTERFACE,
    &xdg_activation_token_v1::INTERFACE,
    &zxdg_decoration_manager_v1::INTERFACE,
    &zxdg_toplevel_decoration_v1::INTERFACE,
    &zxdg_output_manager_v1::INTERFACE,
    &zxdg_output_v1::INTERFACE,
    &xdg_wm_base::INTERFACE,
    &xdg_positioner::INTERFACE,
    &xdg_surface::INTERFACE,
    &xdg_toplevel::INTERFACE,
    &xdg_popup::INTERFACE,
    &xdg_toplevel_icon_manager_v1::INTERFACE,
    &xdg_toplevel_icon_v1::INTERFACE,
];
