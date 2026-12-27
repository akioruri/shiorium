"""Generate synthetic inputs in a new directory for verify-files.mjs."""
import os
import subprocess
import sys
from docx import Document
from openpyxl import Workbook
from pptx import Presentation
from reportlab.pdfgen.canvas import Canvas
from reportlab.lib.utils import ImageReader
from PIL import Image, ImageDraw, ImageFont
from pathlib import Path
directory = Path(sys.argv[1]).resolve()
directory.mkdir(parents=True, exist_ok=False)
os.chdir(directory)
doc=Document()
doc.add_heading('用户研究 · 研究纪要',0)
doc.add_paragraph("需求文档 WordNeedle 针对年度目标")
doc.add_page_break()
doc.add_paragraph("第二页 日程规划")
doc.save('研究纪要.docx')
book=Workbook()
book.active.title='年度预算'
book.active.append(['项目','预算（万元）','负责人'])
book.active.append(['知识体系建设',40,'顾清'])
book.active.append(['设计与研发',25,'李晓'])
book.active.append(['资料整理',16,'小白'])
sheet=book.create_sheet('季度汇总')
sheet.append(['项目','金额'])
sheet.append(['ExcelNeedle',123.4])
book.save('项目预算.xlsx')
ppt=Presentation()
for title, body in [('知识库建设方案','Shiorium  /  2026.12'),('落地规划','SlideNeedle 建设路线')]:
 s=ppt.slides.add_slide(ppt.slide_layouts[0])
 s.shapes.title.text=title
 s.placeholders[1].text=body
ppt.save('建设方案.pptx')
img=Image.new("RGB",(1500,1000),"white")
draw=ImageDraw.Draw(img)
font_path = Path('/System/Library/Fonts/Supplemental/Arial.ttf')
font=ImageFont.truetype(str(font_path) if font_path.exists() else 'DejaVuSans.ttf',68)
draw.text((64,120),"Annual meeting 2026",font=font,fill="black")
draw.text((64,250),"Project Aurora",font=font,fill="black")
heiti = Path(os.getenv('SHIORIUM_TEST_CJK_FONT','/System/Library/Fonts/STHeiti Light.ttc'))
if heiti.exists():
    draw.text((64,380),"项目年度计划",font=ImageFont.truetype(str(heiti),68),fill="black")
    Path("ocr-zh.txt").write_text("年度计划", encoding="utf-8")
img.save('扫描件.png')
pdf=Canvas('大文件.pdf', pageCompression=0)
pdf.setFont('Helvetica-Bold',24)
pdf.drawString(40,765,'Quarterly Report')
pdf.drawString(40,715,'PdfNeedle')
# A long but valid content stream makes the PDF cross multiple storage blocks.
pdf.addLiteral(("% sample " + "0"*120 + "\n")*27000)
pdf.showPage()
pdf.drawImage(ImageReader(img),0,400,590,393)
pdf.showPage()
pdf.save()
Path('大文件.txt').write_text('Project budget 023. 计划方案与近期调研结果。\n'*42000+'\nBigTextNeedle')

if os.getenv("SHIORIUM_TEST_LEGACY"):
    for ext, name in [("doc","研究纪要.docx"),("ppt","建设方案.pptx"),("xls","项目预算.xlsx")]:
        subprocess.run([os.getenv("SHIORIUM_SOFFICE","soffice"),
                        "-env:UserInstallation="+(directory/"profile").as_uri(),
                        "--headless","--convert-to",ext,name],check=True)
