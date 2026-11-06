print "ab"
print 12
print 1.5
putc 10
puts(putc("qr"))
print 65.chr
print 10.chr
puts 255.chr.length
begin
  256.chr
rescue RangeError => e
  puts e.message
end
print true
print false
print "\n"
