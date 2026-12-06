class OpWriteNil
  def initialize
    @w = nil
  end
  def set(x)
    @w = x
  end
  def bump(c)
    @w += c
    p @w
  end
end
a = OpWriteNil.new
a.set(5)
a.bump(2)
b = OpWriteNil.new
begin
  b.bump(1)
rescue NoMethodError => e
  puts e.message
end
