class BadHeader < StandardError
end

class Reader
  def header(buf)
    raise BadHeader, "short" if buf.size < 3
    return buf.fetch(0), buf.fetch(1)
  end
end

r = Reader.new
a, b = r.header([4, 5, 6])
p [a, b]
begin
  r.header([1])
rescue BadHeader => e
  puts e.message
end
