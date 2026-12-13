f = Fiber.new do
  begin
    raise "a"
  rescue
    Fiber.yield 1
    p $!.nil? ? "none" : $!.message
  end
  p $!.nil? ? "none" : $!.message
  2
end #: Fiber[fb_value]
p f.resume
p $!.nil? ? "none" : $!.message
begin
  raise "b"
rescue
  p f.resume
end
p $!.nil? ? "none" : $!.message
f2 = Fiber.new do
  begin
    raise "c"
  rescue
    Fiber.yield 3
  end
  4
end #: Fiber[fb_value]
f2.resume
raise "main error"
