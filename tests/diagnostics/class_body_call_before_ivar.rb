class CbcCounter
  def self.bump = @count += 1

  bump
  @count = 0
end
