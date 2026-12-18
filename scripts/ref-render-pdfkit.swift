import Foundation
import PDFKit
import AppKit
import ImageIO
import UniformTypeIdentifiers

let args = CommandLine.arguments
guard args.count >= 5 else { exit(2) }
let path = args[1], pageNumber = Int(args[2]) ?? 1, dpi = Double(args[3]) ?? 150, outPath = args[4]
guard let doc = PDFDocument(url: URL(fileURLWithPath: path)), let page = doc.page(at: pageNumber - 1) else { exit(1) }
let box = page.bounds(for: .cropBox)
let scale = dpi / 72.0
let w = max(1, Int((box.width * scale).rounded()))
let h = max(1, Int((box.height * scale).rounded()))
let cs = CGColorSpace(name: CGColorSpace.sRGB)!
guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { exit(1) }
ctx.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 1))
ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
ctx.scaleBy(x: scale, y: scale)
page.draw(with: .cropBox, to: ctx)
guard let img = ctx.makeImage() else { exit(1) }
guard let dest = CGImageDestinationCreateWithURL(URL(fileURLWithPath: outPath) as CFURL, UTType.png.identifier as CFString, 1, nil) else { exit(1) }
CGImageDestinationAddImage(dest, img, nil)
exit(CGImageDestinationFinalize(dest) ? 0 : 1)
