class Caller
  def run
    helper
  end

  def helper
    1
  end
end

puts Caller.new.run

class Stranger
  def helper
    2
  end
end
