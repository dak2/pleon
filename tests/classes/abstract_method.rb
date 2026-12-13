class Shape
  def initialize(n)
    @n = n
  end

  def describe
    "#{@n}: #{self.area}"
  end
end

class Square < Shape
  def area
    @n * @n
  end
end

class Blob < Shape
end

puts Square.new(3).describe
begin
  puts Blob.new(2).describe
rescue NoMethodError => e
  puts e.message
end
