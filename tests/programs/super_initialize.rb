class Greeter
  def hi
    "hi"
  end
end

class Counted < Greeter
  def initialize(n)
    @n = n
    super()
  end

  def show
    "#{hi} #{@n}"
  end
end

puts Counted.new(3).show
