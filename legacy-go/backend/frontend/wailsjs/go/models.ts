export namespace handler {
	
	export class ReleaseAsset {
	    name: string;
	    downloadUrl: string;
	    size: number;
	
	    static createFrom(source: any = {}) {
	        return new ReleaseAsset(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.name = source["name"];
	        this.downloadUrl = source["downloadUrl"];
	        this.size = source["size"];
	    }
	}
	export class ReleaseInfo {
	    tagName: string;
	    htmlUrl: string;
	    body: string;
	    publishedAt: string;
	    prerelease: boolean;
	    assets: ReleaseAsset[];
	
	    static createFrom(source: any = {}) {
	        return new ReleaseInfo(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.tagName = source["tagName"];
	        this.htmlUrl = source["htmlUrl"];
	        this.body = source["body"];
	        this.publishedAt = source["publishedAt"];
	        this.prerelease = source["prerelease"];
	        this.assets = this.convertValues(source["assets"], ReleaseAsset);
	    }
	
		convertValues(a: any, classs: any, asMap: boolean = false): any {
		    if (!a) {
		        return a;
		    }
		    if (a.slice && a.map) {
		        return (a as any[]).map(elem => this.convertValues(elem, classs));
		    } else if ("object" === typeof a) {
		        if (asMap) {
		            for (const key of Object.keys(a)) {
		                a[key] = new classs(a[key]);
		            }
		            return a;
		        }
		        return new classs(a);
		    }
		    return a;
		}
	}

}

export namespace main {
	
	export class ConversionRequest {
	    paths: string[];
	    outputDir: string;
	    dbPath?: string;
	    outputFormat: string;
	    mp3Quality: number;
	    concurrency: number;
	    embedMetadata?: boolean;
	
	    static createFrom(source: any = {}) {
	        return new ConversionRequest(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.paths = source["paths"];
	        this.outputDir = source["outputDir"];
	        this.dbPath = source["dbPath"];
	        this.outputFormat = source["outputFormat"];
	        this.mp3Quality = source["mp3Quality"];
	        this.concurrency = source["concurrency"];
	        this.embedMetadata = source["embedMetadata"];
	    }
	}
	export class DroppedPathsRequest {
	    paths: string[];
	    recursive: boolean;
	
	    static createFrom(source: any = {}) {
	        return new DroppedPathsRequest(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.paths = source["paths"];
	        this.recursive = source["recursive"];
	    }
	}
	export class SelectedFile {
	    path: string;
	    name: string;
	    size: number;
	
	    static createFrom(source: any = {}) {
	        return new SelectedFile(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.path = source["path"];
	        this.name = source["name"];
	        this.size = source["size"];
	    }
	}
	export class DroppedPathsResult {
	    files: SelectedFile[];
	    warnings?: string[];
	    truncated: boolean;
	
	    static createFrom(source: any = {}) {
	        return new DroppedPathsResult(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.files = this.convertValues(source["files"], SelectedFile);
	        this.warnings = source["warnings"];
	        this.truncated = source["truncated"];
	    }
	
		convertValues(a: any, classs: any, asMap: boolean = false): any {
		    if (!a) {
		        return a;
		    }
		    if (a.slice && a.map) {
		        return (a as any[]).map(elem => this.convertValues(elem, classs));
		    } else if ("object" === typeof a) {
		        if (asMap) {
		            for (const key of Object.keys(a)) {
		                a[key] = new classs(a[key]);
		            }
		            return a;
		        }
		        return new classs(a);
		    }
		    return a;
		}
	}
	export class LocalMusicGroup {
	    id: string;
	    name: string;
	    icon?: string;
	    iconImg?: string;
	    files: SelectedFile[];
	
	    static createFrom(source: any = {}) {
	        return new LocalMusicGroup(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.id = source["id"];
	        this.name = source["name"];
	        this.icon = source["icon"];
	        this.iconImg = source["iconImg"];
	        this.files = this.convertValues(source["files"], SelectedFile);
	    }
	
		convertValues(a: any, classs: any, asMap: boolean = false): any {
		    if (!a) {
		        return a;
		    }
		    if (a.slice && a.map) {
		        return (a as any[]).map(elem => this.convertValues(elem, classs));
		    } else if ("object" === typeof a) {
		        if (asMap) {
		            for (const key of Object.keys(a)) {
		                a[key] = new classs(a[key]);
		            }
		            return a;
		        }
		        return new classs(a);
		    }
		    return a;
		}
	}
	export class FindLocalMusicResult {
	    groups: LocalMusicGroup[];
	    warnings?: string[];
	    truncated: boolean;
	
	    static createFrom(source: any = {}) {
	        return new FindLocalMusicResult(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.groups = this.convertValues(source["groups"], LocalMusicGroup);
	        this.warnings = source["warnings"];
	        this.truncated = source["truncated"];
	    }
	
		convertValues(a: any, classs: any, asMap: boolean = false): any {
		    if (!a) {
		        return a;
		    }
		    if (a.slice && a.map) {
		        return (a as any[]).map(elem => this.convertValues(elem, classs));
		    } else if ("object" === typeof a) {
		        if (asMap) {
		            for (const key of Object.keys(a)) {
		                a[key] = new classs(a[key]);
		            }
		            return a;
		        }
		        return new classs(a);
		    }
		    return a;
		}
	}
	
	export class RuntimeCacheInfo {
	    root: string;
	    retainedBytes: number;
	    reclaimableBytes: number;
	    reclaimableItems: number;
	    ffmpegBytes: number;
	    webview2Bytes: number;
	    updateBytes: number;
	
	    static createFrom(source: any = {}) {
	        return new RuntimeCacheInfo(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.root = source["root"];
	        this.retainedBytes = source["retainedBytes"];
	        this.reclaimableBytes = source["reclaimableBytes"];
	        this.reclaimableItems = source["reclaimableItems"];
	        this.ffmpegBytes = source["ffmpegBytes"];
	        this.webview2Bytes = source["webview2Bytes"];
	        this.updateBytes = source["updateBytes"];
	    }
	}
	export class RuntimeCacheClearResult {
	    freedBytes: number;
	    removedItems: number;
	    cancelled: boolean;
	    warning?: string;
	    remainingInfo: RuntimeCacheInfo;
	
	    static createFrom(source: any = {}) {
	        return new RuntimeCacheClearResult(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.freedBytes = source["freedBytes"];
	        this.removedItems = source["removedItems"];
	        this.cancelled = source["cancelled"];
	        this.warning = source["warning"];
	        this.remainingInfo = this.convertValues(source["remainingInfo"], RuntimeCacheInfo);
	    }
	
		convertValues(a: any, classs: any, asMap: boolean = false): any {
		    if (!a) {
		        return a;
		    }
		    if (a.slice && a.map) {
		        return (a as any[]).map(elem => this.convertValues(elem, classs));
		    } else if ("object" === typeof a) {
		        if (asMap) {
		            for (const key of Object.keys(a)) {
		                a[key] = new classs(a[key]);
		            }
		            return a;
		        }
		        return new classs(a);
		    }
		    return a;
		}
	}
	
	export class SaveTextFileRequest {
	    defaultFilename: string;
	    content: string;
	    extension: string;
	
	    static createFrom(source: any = {}) {
	        return new SaveTextFileRequest(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.defaultFilename = source["defaultFilename"];
	        this.content = source["content"];
	        this.extension = source["extension"];
	    }
	}
	export class ScanDirectoriesRequest {
	    paths: string[];
	    recursive: boolean;
	    filter: string;
	
	    static createFrom(source: any = {}) {
	        return new ScanDirectoriesRequest(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.paths = source["paths"];
	        this.recursive = source["recursive"];
	        this.filter = source["filter"];
	    }
	}
	export class ScanDirectoryRequest {
	    path: string;
	    recursive: boolean;
	
	    static createFrom(source: any = {}) {
	        return new ScanDirectoryRequest(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.path = source["path"];
	        this.recursive = source["recursive"];
	    }
	}
	export class ScanDirectoryResult {
	    directory: string;
	    files: SelectedFile[];
	    totalSize: number;
	    truncated: boolean;
	    warning?: string;
	
	    static createFrom(source: any = {}) {
	        return new ScanDirectoryResult(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.directory = source["directory"];
	        this.files = this.convertValues(source["files"], SelectedFile);
	        this.totalSize = source["totalSize"];
	        this.truncated = source["truncated"];
	        this.warning = source["warning"];
	    }
	
		convertValues(a: any, classs: any, asMap: boolean = false): any {
		    if (!a) {
		        return a;
		    }
		    if (a.slice && a.map) {
		        return (a as any[]).map(elem => this.convertValues(elem, classs));
		    } else if ("object" === typeof a) {
		        if (asMap) {
		            for (const key of Object.keys(a)) {
		                a[key] = new classs(a[key]);
		            }
		            return a;
		        }
		        return new classs(a);
		    }
		    return a;
		}
	}
	
	export class StartupState {
	    version: string;
	    runtimeReady: boolean;
	    runtimeMessage: string;
	    ffmpegPath?: string;
	    defaultOutputDir: string;
	    defaultConcurrency: number;
	    maxConcurrency: number;
	    maxFileCount: number;
	    supportedExts: string[];
	    dbFound: boolean;
	    dbPath?: string;
	    dbSource?: string;
	
	    static createFrom(source: any = {}) {
	        return new StartupState(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.version = source["version"];
	        this.runtimeReady = source["runtimeReady"];
	        this.runtimeMessage = source["runtimeMessage"];
	        this.ffmpegPath = source["ffmpegPath"];
	        this.defaultOutputDir = source["defaultOutputDir"];
	        this.defaultConcurrency = source["defaultConcurrency"];
	        this.maxConcurrency = source["maxConcurrency"];
	        this.maxFileCount = source["maxFileCount"];
	        this.supportedExts = source["supportedExts"];
	        this.dbFound = source["dbFound"];
	        this.dbPath = source["dbPath"];
	        this.dbSource = source["dbSource"];
	    }
	}
	export class UpdateInstallResult {
	    started: boolean;
	    installerPath?: string;
	    message: string;
	
	    static createFrom(source: any = {}) {
	        return new UpdateInstallResult(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.started = source["started"];
	        this.installerPath = source["installerPath"];
	        this.message = source["message"];
	    }
	}

}

export namespace service {
	
	export class DBStatus {
	    found: boolean;
	    path: string;
	    source: string;
	
	    static createFrom(source: any = {}) {
	        return new DBStatus(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.found = source["found"];
	        this.path = source["path"];
	        this.source = source["source"];
	    }
	}
	export class ScanFileInfo {
	    name: string;
	    ext: string;
	    size: number;
	    modTime: string;
	    fullPath: string;
	
	    static createFrom(source: any = {}) {
	        return new ScanFileInfo(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.name = source["name"];
	        this.ext = source["ext"];
	        this.size = source["size"];
	        this.modTime = source["modTime"];
	        this.fullPath = source["fullPath"];
	    }
	}
	export class ScanFolderInfo {
	    path: string;
	    files: ScanFileInfo[];
	
	    static createFrom(source: any = {}) {
	        return new ScanFolderInfo(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.path = source["path"];
	        this.files = this.convertValues(source["files"], ScanFileInfo);
	    }
	
		convertValues(a: any, classs: any, asMap: boolean = false): any {
		    if (!a) {
		        return a;
		    }
		    if (a.slice && a.map) {
		        return (a as any[]).map(elem => this.convertValues(elem, classs));
		    } else if ("object" === typeof a) {
		        if (asMap) {
		            for (const key of Object.keys(a)) {
		                a[key] = new classs(a[key]);
		            }
		            return a;
		        }
		        return new classs(a);
		    }
		    return a;
		}
	}
	export class ScanResult {
	    totalFiles: number;
	    totalSize: number;
	    folders: ScanFolderInfo[];
	    warnings?: string[];
	
	    static createFrom(source: any = {}) {
	        return new ScanResult(source);
	    }
	
	    constructor(source: any = {}) {
	        if ('string' === typeof source) source = JSON.parse(source);
	        this.totalFiles = source["totalFiles"];
	        this.totalSize = source["totalSize"];
	        this.folders = this.convertValues(source["folders"], ScanFolderInfo);
	        this.warnings = source["warnings"];
	    }
	
		convertValues(a: any, classs: any, asMap: boolean = false): any {
		    if (!a) {
		        return a;
		    }
		    if (a.slice && a.map) {
		        return (a as any[]).map(elem => this.convertValues(elem, classs));
		    } else if ("object" === typeof a) {
		        if (asMap) {
		            for (const key of Object.keys(a)) {
		                a[key] = new classs(a[key]);
		            }
		            return a;
		        }
		        return new classs(a);
		    }
		    return a;
		}
	}

}

