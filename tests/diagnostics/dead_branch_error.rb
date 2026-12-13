# Not the retry's errors: dropping the never-run `v` would add one.
class DeadError
  def initialize
    @m = nil
  end

  def run
    p [1, 2].map { |v| @m ? v : nil }
  end
end

DeadError.new.run
p 1 + "x"
